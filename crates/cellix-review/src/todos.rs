//! To-dos: the workspace's shared list. Agents' hooks and `cellix todo` append what happened
//! to `.cellix/todos.jsonl`, and the list is worked out from it whenever it's read, so no two
//! writers need to agree. One level of sub-tasks: a parent's state follows its children's.
//! Times are milliseconds since the epoch.

#[cfg(unix)]
pub mod external;

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// The log, one event a line, under the project.
const FILE: &str = ".cellix/todos.jsonl";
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

/// One item in a `replace`, as an agent's `TodoWrite` gives it. The id is Cellix's own: a
/// mirror writes the ids it matched or minted, so every reader of the log agrees on them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mirrored {
    #[serde(default)]
    pub id: Option<String>,
    /// The number the mirror gave a new item, as every writer gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u64>,
    pub text: String,
    pub state: State,
    #[serde(default)]
    pub active: String,
}

/// A to-do's id and the number it was given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Numbered {
    pub id: String,
    pub number: u64,
}

/// One thing that happened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    /// A to-do was added. `parent` names a top-level item, and only one level is kept.
    Add {
        at: u64,
        id: String,
        text: String,
        #[serde(default)]
        owner: String,
        #[serde(default)]
        source: String,
        #[serde(default)]
        parent: Option<String>,
        #[serde(default)]
        active: String,
        /// What it's about, as Markdown, written with the create so the two are one line:
        /// a create that failed leaves nothing to retry twice.
        #[serde(default)]
        description: String,
        /// The comment it's made from, when it's made from one.
        #[serde(default)]
        comment: Option<CommentLink>,
        /// Its number, as the writer saw the sequence. A number another writer gave first
        /// is given the next one free as the log is read, so two adds at once never share
        /// one; a log from before numbers has none, and is numbered as it's read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        number: Option<u64>,
        /// How much it matters, written with it when it's made with one.
        #[serde(default, skip_serializing_if = "Priority::is_none")]
        priority: Priority,
    },
    /// How much an item matters changed. A Cellix from before priorities skips the line.
    Priority {
        at: u64,
        id: String,
        priority: Priority,
    },
    /// Who answers for an item changed: "you", or the agent it was given to, by its tab's
    /// name. A Cellix from before owners could change skips the line.
    Owner { at: u64, id: String, owner: String },
    /// The numbers a log from before them was given as it was read, written back once so
    /// they're the log's own. A Cellix from before numbers skips the line, as it skips any
    /// it can't read.
    Number { at: u64, numbers: Vec<Numbered> },
    /// An implementation report for one unchanged leaf at a witnessed journal position.
    /// The operation ID lets the sender recognize a completed append after interruption.
    FinishLeaf {
        at: u64,
        id: String,
        operation: String,
        expected_events: usize,
        number: u64,
    },
    /// One item changed state.
    Set { at: u64, id: String, state: State },
    /// A parent and every child of it changed state at once: the parent's box.
    Group {
        at: u64,
        parent: String,
        state: State,
    },
    /// An item's words changed.
    Edit { at: u64, id: String, text: String },
    /// An item's active form changed.
    Active { at: u64, id: String, text: String },
    /// What an item is about: its description, as Markdown.
    Describe { at: u64, id: String, text: String },
    /// An item was removed, and a parent takes its children with it.
    Remove { at: u64, id: String },
    /// Every finished top-level group went, as Clear done does.
    Clear { at: u64 },
    /// An agent's whole list, as its `TodoWrite` gives it.
    Replace {
        at: u64,
        source: String,
        owner: String,
        items: Vec<Mirrored>,
    },
}

impl Event {
    pub fn at(&self) -> u64 {
        match self {
            Event::Add { at, .. }
            | Event::FinishLeaf { at, .. }
            | Event::Set { at, .. }
            | Event::Group { at, .. }
            | Event::Edit { at, .. }
            | Event::Active { at, .. }
            | Event::Describe { at, .. }
            | Event::Remove { at, .. }
            | Event::Clear { at }
            | Event::Number { at, .. }
            | Event::Priority { at, .. }
            | Event::Owner { at, .. }
            | Event::Replace { at, .. } => *at,
        }
    }
}

/// Milliseconds since the epoch, now.
pub fn now() -> u64 {
    crate::tasks::now()
}

/// A short id, from the clock's nanoseconds, the process and a counter, so writers at once
/// can't mint the same one. The CLI takes a prefix.
pub fn mint_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    format!(
        "{:x}{:02x}{:x}",
        nanos & 0xffff_ffff,
        std::process::id() & 0xff,
        seq & 0xfff
    )
}

/// The most of a to-do's words kept.
pub fn clip(text: &str) -> String {
    clip_to(text, TEXT_LENGTH)
}

/// `text` kept to `most` characters, its end marked with an ellipsis where it was cut.
fn clip_to(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

fn file(root: &Path) -> PathBuf {
    root.join(FILE)
}

/// Adds an event to the project's log. One short write in append mode, so agents' hooks, the
/// CLI and the app at once don't tear each other's lines.
pub fn record(root: &Path, event: &Event) -> io::Result<()> {
    let path = file(root);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
        crate::tasks::ignore_own_files(folder)?;
    }
    let mut line = serde_json::to_string(event)?;
    line.push('\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

/// Every event in the project's log, in the order written. A line that can't be read, as one
/// cut short by a full disk in the middle of a character, is skipped, and only that line.
pub fn load(root: &Path) -> Vec<Event> {
    fs::read(file(root))
        .unwrap_or_default()
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect()
}

/// When and how big the log was last seen, to know when to read it again. The length catches
/// a write in the same clock tick as the last.
pub fn changed(root: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(file(root)).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// The list the log makes, in the order its items first appeared.
pub fn list(root: &Path) -> Vec<Item> {
    list_from(&load(root))
}

/// The list a run of events makes.
pub fn list_from(events: &[Event]) -> Vec<Item> {
    replay(events).0
}

/// The list a run of events makes, and the number the next to-do gets: one past every
/// number given, a removed item's included, so none is given twice.
pub fn replay(events: &[Event]) -> (Vec<Item>, u64) {
    let mut items = Vec::new();
    let mut next = 1;
    apply_to_at(&mut items, &mut next, events, 0);
    (items, next)
}

/// Validate explicit sequence numbers before replaying an untrusted journal.
pub fn checked_replay(events: &[Event]) -> io::Result<(Vec<Item>, u64)> {
    let mut largest = 0;
    let mut additions = 0u64;
    for event in events {
        match event {
            Event::Add { number, .. } => {
                largest = largest.max(number.unwrap_or(0));
                additions += 1;
            }
            Event::Number { numbers, .. } => {
                largest = largest.max(numbers.iter().map(|n| n.number).max().unwrap_or(0));
            }
            Event::Replace { items, .. } => {
                largest = largest.max(items.iter().filter_map(|i| i.number).max().unwrap_or(0));
                additions += items.len() as u64;
            }
            _ => {}
        }
    }
    if largest > u64::MAX - additions - 2 {
        return Err(io::Error::other("Work log numbers need local review."));
    }
    Ok(replay(events))
}

/// The number `wanted` stands for once the sequence has reached `next`: itself when no
/// number at or past it was given yet, the next free one when another writer took it first.
fn take_number(next: &mut u64, wanted: Option<u64>) -> u64 {
    let number = wanted.filter(|n| *n >= *next).unwrap_or(*next);
    *next = number + 1;
    number
}

/// Applies the log's new events to a list already made, as a view does each time a writer
/// appends: reading a long log whole for one line made every agent's edit read all of it. The
/// ids are found again in one pass first, and each item's shown state follows its children's,
/// as after a whole read.
pub fn apply_to(items: &mut Vec<Item>, next: &mut u64, events: &[Event]) {
    // Existing callers without a journal cursor can replay ordinary edits.
    // A conditional report needs a known position before changing any state.
    let start = (items.is_empty() && *next == 1).then_some(0);
    append_events(items, next, events, start);
}

/// Apply a suffix whose preceding event count is known, including conditional
/// harness reports. When another native writer won the append, the report is inert.
pub fn apply_to_at(items: &mut Vec<Item>, next: &mut u64, events: &[Event], start: usize) {
    append_events(items, next, events, Some(start));
}

fn append_events(items: &mut Vec<Item>, next: &mut u64, events: &[Event], start: Option<usize>) {
    // Where each id is, once, so an event about it doesn't look through the list: five
    // thousand adds looked through five thousand items each, on every read of the log, and
    // every agent's edit makes a running Cellix read it again.
    let mut ids: HashMap<String, usize> = HashMap::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        ids.insert(item.id.clone(), at);
    }
    for (offset, event) in events.iter().enumerate() {
        let position = start.and_then(|start| start.checked_add(offset));
        apply(items, &mut ids, next, event, position);
    }
    let shown = effective_states(items);
    for (item, state) in items.iter_mut().zip(shown) {
        item.effective = state;
    }
}

/// The events written after `offset`, and where to start next: a line still being written
/// waits for its newline, so a writer's half line is neither read nor lost. `None` when the
/// log can't be read or has grown shorter than `offset`, where only a whole read is right.
pub fn load_from(root: &Path, offset: u64) -> Option<(Vec<Event>, u64)> {
    // Only what came is read: seeking past the history keeps a long log's bytes off the read.
    let mut log = fs::File::open(file(root)).ok()?;
    if log.metadata().ok()?.len() < offset {
        return None;
    }
    log.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::new();
    log.read_to_end(&mut bytes).ok()?;
    let end = if bytes.last() == Some(&b'\n') {
        bytes.len()
    } else {
        // The last line has no newline yet: stop after the one before it, or where we began.
        bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |at| at + 1)
    };
    let events = bytes[..end]
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect();
    Some((events, offset + end as u64))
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

/// Finds each id's place again, after an event that removed or moved items.
fn reindex(items: &[Item], ids: &mut HashMap<String, usize>) {
    ids.clear();
    ids.extend(
        items
            .iter()
            .enumerate()
            .map(|(at, item)| (item.id.clone(), at)),
    );
}

fn apply(
    items: &mut Vec<Item>,
    ids: &mut HashMap<String, usize>,
    next: &mut u64,
    event: &Event,
    position: Option<usize>,
) {
    match event {
        Event::Add {
            at,
            id,
            text,
            owner,
            source,
            parent,
            active,
            description,
            comment,
            number,
            priority,
        } => {
            if ids.contains_key(id.as_str()) {
                return;
            }
            let kept = number.is_some();
            let number = take_number(next, *number);
            // One level: a parent has to be a top-level item itself.
            let parent = parent.as_ref().and_then(|wanted| {
                let at = *ids.get(wanted.as_str())?;
                let item = &items[at];
                item.parent.is_none().then(|| item.id.clone())
            });
            items.push(Item {
                id: id.clone(),
                number,
                kept,
                text: clip(text),
                active: clip(active),
                state: State::Todo,
                effective: State::Todo,
                owner: owner.clone(),
                source: source.clone(),
                parent,
                description: clip_to(description, DESCRIPTION_LENGTH),
                comment: comment.clone(),
                priority: *priority,
                at: *at,
            });
            ids.insert(id.clone(), items.len() - 1);
        }
        Event::Priority { id, priority, .. } => {
            if let Some(&at) = ids.get(id.as_str()) {
                items[at].priority = *priority;
            }
        }
        Event::Owner { id, owner, .. } => {
            if let Some(&at) = ids.get(id.as_str()) {
                items[at].owner = clip(owner);
            }
        }
        Event::Number { numbers, .. } => {
            for given in numbers {
                if let Some(&at) = ids.get(given.id.as_str()) {
                    items[at].number = given.number;
                    items[at].kept = true;
                }
                *next = (*next).max(given.number + 1);
            }
        }
        Event::FinishLeaf {
            id,
            expected_events,
            number,
            ..
        } => {
            if Some(*expected_events) == position
                && let Some(&at) = ids.get(id)
                && items[at].number == *number
                && !items.iter().any(|item| item.parent.as_deref() == Some(id))
            {
                items[at].state = State::Done;
            }
        }
        Event::Set { id, state, .. } => {
            if let Some(&at) = ids.get(id.as_str()) {
                items[at].state = *state;
            }
        }
        Event::Group { parent, state, .. } => {
            for item in items.iter_mut() {
                if item.id == *parent || item.parent.as_deref() == Some(parent.as_str()) {
                    item.state = *state;
                }
            }
        }
        Event::Edit { id, text, .. } => {
            if let Some(&at) = ids.get(id.as_str()) {
                items[at].text = clip(text);
            }
        }
        Event::Active { id, text, .. } => {
            if let Some(&at) = ids.get(id.as_str()) {
                items[at].active = clip(text);
            }
        }
        Event::Describe { id, text, .. } => {
            if let Some(&at) = ids.get(id.as_str()) {
                items[at].description = clip_to(text, DESCRIPTION_LENGTH);
            }
        }
        Event::Remove { id, .. } => {
            drop_item(items, id);
            reindex(items, ids);
        }
        Event::Clear { .. } => {
            // Only finished top-level groups go; a done child under an unfinished parent is
            // part of a group still under way and stays.
            let shown = effective_states(items);
            let done: Vec<String> = items
                .iter()
                .zip(shown)
                .filter(|(item, state)| item.parent.is_none() && *state == State::Done)
                .map(|(item, _)| item.id.clone())
                .collect();
            for id in done {
                drop_item(items, &id);
            }
            reindex(items, ids);
        }
        Event::Replace {
            source,
            owner,
            items: new,
            at,
        } => {
            apply_replace(items, source, owner, new, (*at, next));
            reindex(items, ids);
        }
    }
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

/// Removes an item and its children.
fn drop_item(items: &mut Vec<Item>, id: &str) {
    items.retain(|item| item.id != id && item.parent.as_deref() != Some(id));
}

fn apply_replace(
    items: &mut Vec<Item>,
    source: &str,
    owner: &str,
    new: &[Mirrored],
    (at, next): (u64, &mut u64),
) {
    let old: Vec<Item> = items
        .iter()
        .filter(|item| item.source == source && item.parent.is_none())
        .cloned()
        .collect();
    let old_ids: Vec<String> = old.iter().map(|item| item.id.clone()).collect();
    let merged = if new.iter().any(|item| item.id.is_some()) {
        merge_with_ids(&old, new, source, owner, (at, next))
    } else {
        let fresh: Vec<(String, State, String)> = new
            .iter()
            .map(|item| (item.text.clone(), item.state, item.active.clone()))
            .collect();
        merge(&old, &fresh, source, owner, (at, next))
    };
    for id in old_ids {
        if !merged.iter().any(|item| item.id == id) {
            drop_item(items, &id);
        }
    }
    for item in merged {
        if let Some(existing) = items.iter_mut().find(|existing| existing.id == item.id) {
            *existing = item;
        } else {
            items.push(item);
        }
    }
}

/// The merge a `TodoWrite` makes: text first, then the same list index for what's left. A
/// matched item keeps its id, its time and its place, and any children the person added under
/// it; a new one mints an id and comes after; an old one that's gone is removed.
fn merge(
    old: &[Item],
    new: &[(String, State, String)],
    source: &str,
    owner: &str,
    (at, next): (u64, &mut u64),
) -> Vec<Item> {
    let mut taken = vec![false; old.len()];
    let mut matched: Vec<Option<usize>> = vec![None; new.len()];
    for (ni, (text, _, _)) in new.iter().enumerate() {
        if let Some(oi) = (0..old.len()).find(|oi| !taken[*oi] && old[*oi].text == *text) {
            taken[oi] = true;
            matched[ni] = Some(oi);
        }
    }
    for (ni, chosen) in matched.iter_mut().enumerate() {
        if chosen.is_none() && ni < old.len() && !taken[ni] {
            taken[ni] = true;
            *chosen = Some(ni);
        }
    }
    let mut out = Vec::new();
    for (oi, item) in old.iter().enumerate() {
        if let Some(ni) = matched.iter().position(|chosen| *chosen == Some(oi)) {
            let (text, state, active) = &new[ni];
            out.push(Item {
                id: item.id.clone(),
                number: item.number,
                kept: item.kept,
                text: clip(text),
                active: clip(active),
                state: *state,
                effective: *state,
                owner: owner.to_string(),
                source: source.to_string(),
                parent: None,
                description: item.description.clone(),
                comment: item.comment.clone(),
                priority: item.priority,
                at: item.at,
            });
        }
    }
    for (ni, (text, state, active)) in new.iter().enumerate() {
        if matched[ni].is_none() {
            // Minted on this read, the id is this read's own, and no number written back
            // could name it again: there's nothing to keep, the log's order numbers it.
            out.push(Item {
                id: mint_id(),
                number: take_number(next, None),
                kept: true,
                text: clip(text),
                active: clip(active),
                state: *state,
                effective: *state,
                owner: owner.to_string(),
                source: source.to_string(),
                parent: None,
                description: String::new(),
                comment: None,
                priority: Priority::None,
                at,
            });
        }
    }
    out
}

/// The merge when the event carries Cellix's ids, which every mirror writes: a matched id
/// keeps its place and children, an id not there is new, and the rest of the old goes.
fn merge_with_ids(
    old: &[Item],
    new: &[Mirrored],
    source: &str,
    owner: &str,
    (at, next): (u64, &mut u64),
) -> Vec<Item> {
    let mut out = Vec::new();
    for item in old {
        if let Some(given) = new
            .iter()
            .find(|given| given.id.as_deref() == Some(item.id.as_str()))
        {
            out.push(Item {
                id: item.id.clone(),
                number: item.number,
                kept: item.kept,
                text: clip(&given.text),
                active: clip(&given.active),
                state: given.state,
                effective: given.state,
                owner: owner.to_string(),
                source: source.to_string(),
                parent: None,
                description: item.description.clone(),
                comment: item.comment.clone(),
                priority: item.priority,
                at: item.at,
            });
        }
    }
    for given in new {
        let matched = given
            .id
            .as_deref()
            .is_some_and(|id| old.iter().any(|item| item.id == id));
        if !matched {
            out.push(Item {
                id: given.id.clone().unwrap_or_else(mint_id),
                number: take_number(next, given.number),
                kept: given.number.is_some() || given.id.is_none(),
                text: clip(&given.text),
                active: clip(&given.active),
                state: given.state,
                effective: given.state,
                owner: owner.to_string(),
                source: source.to_string(),
                parent: None,
                description: String::new(),
                comment: None,
                priority: Priority::None,
                at,
            });
        }
    }
    out
}

/// Mirrors an agent's whole list for `source`. A list that changes nothing in text, state,
/// active or order writes nothing, since `TodoWrite` is called again and again. Returns
/// whether a line was written.
pub fn mirror(
    root: &Path,
    source: &str,
    owner: &str,
    new: &[Mirrored],
    at: u64,
) -> io::Result<bool> {
    let (items, mut next) = replay(&load(root));
    let old: Vec<Item> = items
        .into_iter()
        .filter(|item| item.source == source && item.parent.is_none())
        .collect();
    let fresh: Vec<(String, State, String)> = new
        .iter()
        .map(|item| (item.text.clone(), item.state, item.active.clone()))
        .collect();
    let merged = merge(&old, &fresh, source, owner, (at, &mut next));
    let same = merged.len() == old.len()
        && merged.iter().zip(&old).all(|(now, before)| {
            now.text == before.text
                && now.state == before.state
                && now.active == before.active
                && now.owner == before.owner
        });
    if same {
        return Ok(false);
    }
    let items = merged
        .into_iter()
        .map(|item| Mirrored {
            id: Some(item.id),
            number: Some(item.number),
            text: item.text,
            state: item.state,
            active: item.active,
        })
        .collect();
    record(
        root,
        &Event::Replace {
            at,
            source: source.to_string(),
            owner: owner.to_string(),
            items,
        },
    )?;
    Ok(true)
}

/// Adds a to-do and returns its id. `parent` names a top-level item.
pub fn add(
    root: &Path,
    text: &str,
    owner: &str,
    source: &str,
    parent: Option<&str>,
    active: &str,
) -> io::Result<String> {
    add_with(root, text, owner, source, parent, active, "")
}

/// Adds a to-do with what it's about, in one line of the log: a create and its description
/// go together or not at all, so a failed one leaves nothing to write twice.
pub fn add_with(
    root: &Path,
    text: &str,
    owner: &str,
    source: &str,
    parent: Option<&str>,
    active: &str,
    description: &str,
) -> io::Result<String> {
    add_linked(root, text, owner, source, parent, active, description, None)
}

/// Adds a to-do made from a comment, its link written with it in the same line, for the same
/// reason its description is: a create that failed leaves nothing to retry twice.
#[allow(clippy::too_many_arguments)]
pub fn add_linked(
    root: &Path,
    text: &str,
    owner: &str,
    source: &str,
    parent: Option<&str>,
    active: &str,
    description: &str,
    comment: Option<CommentLink>,
) -> io::Result<String> {
    add_new(
        root,
        New {
            text,
            owner,
            source,
            parent,
            active,
            description,
            comment,
            priority: Priority::None,
        },
    )
}

/// What a new to-do is made with, all of it written in its one line of the log.
#[derive(Clone, Debug, Default)]
pub struct New<'a> {
    pub text: &'a str,
    pub owner: &'a str,
    pub source: &'a str,
    pub parent: Option<&'a str>,
    pub active: &'a str,
    pub description: &'a str,
    pub comment: Option<CommentLink>,
    pub priority: Priority,
}

/// Adds a to-do with all it's made with, in one line of the log, and returns its id.
pub fn add_new(root: &Path, new: New) -> io::Result<String> {
    add_as(root, &mint_id(), new)
}

/// `add_new`, under an id the caller chose: one an agent's own task id gives, so its later
/// updates find the item without a map of their own.
pub fn add_as(root: &Path, id: &str, new: New) -> io::Result<String> {
    // A child written under a parent that's gone would come back as a top-level row when the
    // log is read, so the write is refused instead. The read and the append aren't one step:
    // a parent removed between them is still missed, and the next read shows the child at the
    // top unless a reader treats a missing parent as a child gone too. The same read gives
    // the next number; another writer's add between them takes it first, and this one is
    // read as the next free number after it.
    let (items, next) = replay(&load(root));
    if let Some(parent) = new.parent {
        match items.into_iter().find(|item| item.id == parent) {
            Some(item) if item.parent.is_none() => {}
            Some(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a sub-task can't have sub-tasks",
                ));
            }
            None => {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "the to-do it was a sub-task of is gone",
                ));
            }
        }
    }
    record(root, &new.event(id, next))?;
    Ok(id.to_owned())
}

impl New<'_> {
    fn event(self, id: &str, next: u64) -> Event {
        let New {
            text,
            owner,
            source,
            parent,
            active,
            description,
            comment,
            priority,
        } = self;
        Event::Add {
            at: now(),
            id: id.to_owned(),
            text: clip(text),
            owner: owner.to_string(),
            source: source.to_string(),
            parent: parent.map(str::to_string),
            active: clip(active),
            description: clip_to(description, DESCRIPTION_LENGTH),
            comment,
            number: Some(next),
            priority,
        }
    }
}

/// The number the log gives the to-do `id`, as it reads now: what `add` says it made.
pub fn number_of(root: &Path, id: &str) -> Option<u64> {
    list(root)
        .into_iter()
        .find(|item| item.id == id)
        .map(|item| item.number)
}

/// Writes back, in one line, the numbers a log from before them was given as it was read,
/// so they're the log's own from then on. Nothing is written when every number is already
/// kept; returns whether a line was written.
pub fn keep_numbers(root: &Path, items: &[Item]) -> io::Result<bool> {
    let numbers: Vec<Numbered> = items
        .iter()
        .filter(|item| !item.kept)
        .map(|item| Numbered {
            id: item.id.clone(),
            number: item.number,
        })
        .collect();
    if numbers.is_empty() {
        return Ok(false);
    }
    record(root, &Event::Number { at: now(), numbers })?;
    Ok(true)
}

/// Sets a to-do's state. A parent with children sets its whole group, as its box does.
pub fn set(root: &Path, id: &str, state: State) -> io::Result<()> {
    let items = list(root);
    let grouped = items.iter().any(|item| item.parent.as_deref() == Some(id));
    if grouped {
        record(
            root,
            &Event::Group {
                at: now(),
                parent: id.to_string(),
                state,
            },
        )
    } else {
        record(
            root,
            &Event::Set {
                at: now(),
                id: id.to_string(),
                state,
            },
        )
    }
}

/// Says how much a to-do matters.
pub fn prioritize(root: &Path, id: &str, priority: Priority) -> io::Result<()> {
    record(
        root,
        &Event::Priority {
            at: now(),
            id: id.to_string(),
            priority,
        },
    )
}

/// Says who answers for a to-do: "you", or the agent it's given to, by its tab's name.
pub fn own(root: &Path, id: &str, owner: &str) -> io::Result<()> {
    let owner = owner.trim();
    record(
        root,
        &Event::Owner {
            at: now(),
            id: id.to_string(),
            owner: clip(if owner.is_empty() { YOU } else { owner }),
        },
    )
}

pub fn edit(root: &Path, id: &str, text: &str) -> io::Result<()> {
    record(
        root,
        &Event::Edit {
            at: now(),
            id: id.to_string(),
            text: clip(text),
        },
    )
}

/// Writes what a to-do is about: its description, as Markdown.
pub fn describe(root: &Path, id: &str, text: &str) -> io::Result<()> {
    record(
        root,
        &Event::Describe {
            at: now(),
            id: id.to_string(),
            text: clip_to(text, DESCRIPTION_LENGTH),
        },
    )
}

pub fn active(root: &Path, id: &str, text: &str) -> io::Result<()> {
    record(
        root,
        &Event::Active {
            at: now(),
            id: id.to_string(),
            text: clip(text),
        },
    )
}

pub fn remove(root: &Path, id: &str) -> io::Result<()> {
    record(
        root,
        &Event::Remove {
            at: now(),
            id: id.to_string(),
        },
    )
}

pub fn clear_done(root: &Path) -> io::Result<()> {
    record(root, &Event::Clear { at: now() })
}

/// The id as a person says it: its first four letters, which the CLI takes as a prefix. Two
/// to-dos can share one, so a key is checked to match one.
pub fn short(id: &str) -> &str {
    id.get(..4).unwrap_or(id)
}

/// The item `key` names: its number (`12` or `#12`), its id, a unique prefix of one, or its
/// words exactly. A key that matches more than one thing names none.
pub fn find<'a>(items: &'a [Item], key: &str) -> Option<&'a Item> {
    // The list shows a number as `#12`, and once showed an id as `#59c1`; pasted into a
    // command, that's what names it.
    let key = key.strip_prefix('#').unwrap_or(key);
    // A number first: it's what the list, the dialog and an agent say. An id written in
    // digits alone is still found by the rest when no number is that.
    if !key.is_empty()
        && key.bytes().all(|byte| byte.is_ascii_digit())
        && let Ok(number) = key.parse::<u64>()
        && let Some(item) = items.iter().find(|item| item.number == number)
    {
        return Some(item);
    }
    if let Some(item) = items.iter().find(|item| item.id == key) {
        return Some(item);
    }
    let by_prefix: Vec<&Item> = items
        .iter()
        .filter(|item| item.id.starts_with(key))
        .collect();
    if by_prefix.len() == 1 {
        return Some(by_prefix[0]);
    }
    let by_text: Vec<&Item> = items.iter().filter(|item| item.text == key).collect();
    if by_text.len() == 1 {
        return Some(by_text[0]);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn add_event(id: &str, text: &str, owner: &str, source: &str, parent: Option<&str>) -> Event {
        Event::Add {
            at: 1,
            id: id.to_string(),
            text: text.to_string(),
            owner: owner.to_string(),
            source: source.to_string(),
            parent: parent.map(str::to_string),
            active: String::new(),
            description: String::new(),
            comment: None,
            number: None,
            priority: Priority::None,
        }
    }

    fn set_event(id: &str, state: State) -> Event {
        Event::Set {
            at: 2,
            id: id.to_string(),
            state,
        }
    }

    #[test]
    fn to_dos_are_read_from_a_log_that_skips_what_it_cant_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let folder = root.join(".cellix");
        fs::create_dir_all(&folder).unwrap();
        // An ignore file from before the to-do log learns it, as it learns every name.
        fs::write(folder.join(".gitignore"), "threads.json\n").unwrap();
        record(root, &add_event("p", "Fix the sort", YOU, YOU, None)).unwrap();
        record(root, &add_event("c1", "Read the code", YOU, YOU, Some("p"))).unwrap();
        record(
            root,
            &add_event("c2", "Swap the lists", YOU, YOU, Some("p")),
        )
        .unwrap();
        record(root, &set_event("c1", State::Done)).unwrap();
        record(root, &set_event("c2", State::Done)).unwrap();
        // The parent's own state is ignored while it has children.
        record(root, &set_event("p", State::Todo)).unwrap();
        // A line cut short, as a full disk cuts one.
        let path = folder.join("todos.jsonl");
        let mut text = fs::read_to_string(&path).unwrap();
        text.push_str("{\"kind\":\"pro");
        fs::write(&path, text).unwrap();

        let items = list(root);
        assert_eq!(items.len(), 3, "{items:?}");
        assert_eq!(
            items.iter().find(|item| item.id == "c1").unwrap().state,
            State::Done
        );
        let parent = items.iter().find(|item| item.id == "p").unwrap();
        assert_eq!(effective(parent, &items), State::Done);
        assert_eq!(children(&items, "p").count(), 2);
        assert_eq!(top_level(&items).count(), 1);

        let ignore = fs::read_to_string(folder.join(".gitignore")).unwrap();
        assert!(ignore.lines().any(|line| line == "todos.jsonl"), "{ignore}");
        assert!(ignore.lines().any(|line| line == "tasks.jsonl"), "{ignore}");
        assert!(changed(root).is_some());
    }

    #[test]
    fn a_mirror_replace_keeps_ids_and_person_children() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = "claude:s";
        let mirrored = |text: &str, state: State| Mirrored {
            id: None,
            number: None,
            text: text.to_string(),
            state,
            active: String::new(),
        };
        assert!(
            mirror(
                root,
                source,
                "Claude Code",
                &[mirrored("One", State::Todo), mirrored("Two", State::Todo)],
                10
            )
            .unwrap()
        );
        let first = list(root);
        let one = first.iter().find(|item| item.text == "One").unwrap();
        let first_ids: Vec<String> = first
            .iter()
            .filter(|item| item.source == source)
            .map(|item| item.id.clone())
            .collect();
        // The person nests a detail under the agent's first item.
        add(root, "A detail", YOU, YOU, Some(&one.id), "").unwrap();

        // The agent keeps One, finishes Two and adds Three.
        assert!(
            mirror(
                root,
                source,
                "Claude Code",
                &[
                    mirrored("One", State::Todo),
                    mirrored("Two", State::Done),
                    mirrored("Three", State::Todo)
                ],
                20
            )
            .unwrap()
        );
        let items = list(root);
        assert!(items.iter().any(|item| item.text == "A detail"));
        let two = items.iter().find(|item| item.text == "Two").unwrap();
        assert_eq!(two.state, State::Done);
        assert_eq!(two.id, first_ids[1], "a matched item keeps its id");
        assert_eq!(items.iter().filter(|item| item.source == source).count(), 3);
        let detail = items.iter().find(|item| item.text == "A detail").unwrap();
        assert_eq!(detail.parent.as_deref(), Some(first_ids[0].as_str()));

        // The same list again writes nothing.
        let path = root.join(".cellix").join("todos.jsonl");
        let len = fs::metadata(&path).unwrap().len();
        assert!(
            !mirror(
                root,
                source,
                "Claude Code",
                &[
                    mirrored("One", State::Todo),
                    mirrored("Two", State::Done),
                    mirrored("Three", State::Todo)
                ],
                30
            )
            .unwrap()
        );
        assert_eq!(fs::metadata(&path).unwrap().len(), len);
    }

    #[test]
    fn a_parents_box_groups_its_children_and_clear_takes_only_finished_groups() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        record(root, &add_event("p", "Group", YOU, YOU, None)).unwrap();
        record(root, &add_event("c1", "One", YOU, YOU, Some("p"))).unwrap();
        record(root, &add_event("c2", "Two", YOU, YOU, Some("p"))).unwrap();
        record(root, &add_event("q", "Other", YOU, YOU, None)).unwrap();
        record(root, &add_event("q1", "Detail", YOU, YOU, Some("q"))).unwrap();
        record(root, &add_event("q2", "More", YOU, YOU, Some("q"))).unwrap();
        record(root, &set_event("q1", State::Done)).unwrap();
        set(root, "p", State::Done).unwrap();
        let items = list(root);
        let p = items.iter().find(|item| item.id == "p").unwrap();
        assert_eq!(effective(p, &items), State::Done);
        assert_eq!(children(&items, "p").count(), 2);
        assert!(children(&items, "p").all(|child| child.state == State::Done));

        clear_done(root).unwrap();
        let items = list(root);
        assert!(
            items
                .iter()
                .all(|item| item.id != "p" && item.id != "c1" && item.id != "c2")
        );
        assert!(
            items.iter().any(|item| item.id == "q"),
            "an unfinished group stays"
        );
        assert!(
            items.iter().any(|item| item.id == "q1"),
            "its done child stays"
        );
        assert!(items.iter().any(|item| item.id == "q2"));
    }

    #[test]
    fn two_threads_appending_keep_every_line_whole() {
        let dir = tempfile::tempdir().unwrap();
        let root = Arc::new(dir.path().to_path_buf());
        let mut threads = Vec::new();
        for thread in 0..2 {
            let root = Arc::clone(&root);
            threads.push(std::thread::spawn(move || {
                for number in 0..20 {
                    add(&root, &format!("{thread}-{number}"), YOU, YOU, None, "").unwrap();
                }
            }));
        }
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(load(&root).len(), 40);
        let items = list(&root);
        assert_eq!(items.len(), 40);
        let ids: std::collections::HashSet<&str> =
            items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids.len(), 40, "ids are not minted twice");
    }

    /// What a to-do is about is kept as it was last written, and survives the agent's next
    /// whole list.
    #[test]
    fn a_description_is_kept_and_the_mirror_leaves_it_alone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let id = add(root, "Fix the sort", YOU, YOU, None, "").unwrap();
        describe(root, &id, "The list has two sort keys.").unwrap();
        let items = list(root);
        assert_eq!(items[0].description, "The list has two sort keys.");
        // The agent states its whole list again with the same words: the id and the
        // description stay.
        let mirrored = [Mirrored {
            id: Some(id.clone()),
            number: None,
            text: "Fix the sort".into(),
            state: State::Doing,
            active: "Fixing".into(),
        }];
        mirror(root, "claude:s1", "Claude Code", &mirrored, 2).unwrap();
        let items = list(root);
        assert_eq!(items[0].id, id);
        assert_eq!(items[0].description, "The list has two sort keys.");
        // Written again, the last one is what shows.
        describe(root, &id, "Two keys, and one of them is wrong.").unwrap();
        assert_eq!(
            list(root)[0].description,
            "Two keys, and one of them is wrong."
        );
    }

    /// A removal re-finds the ids after it: what comes later lands on the right item, and the
    /// removed id is free again, as it was when the list was looked through for each add.
    #[test]
    fn a_removal_re_finds_the_ids_that_follow_it() {
        let add = |at: u64, id: &str, text: &str| Event::Add {
            at,
            id: id.into(),
            text: text.into(),
            owner: YOU.into(),
            source: YOU.into(),
            parent: None,
            active: String::new(),
            description: String::new(),
            comment: None,
            number: None,
            priority: Priority::None,
        };
        let items = list_from(&[
            add(1, "a", "First"),
            add(2, "b", "Second"),
            Event::Remove {
                at: 3,
                id: "a".into(),
            },
            Event::Set {
                at: 4,
                id: "b".into(),
                state: State::Done,
            },
            add(5, "a", "Again"),
        ]);
        let texts: Vec<&str> = items.iter().map(|item| item.text.as_str()).collect();
        assert_eq!(texts, ["Second", "Again"]);
        assert_eq!(items[0].state, State::Done);
    }

    /// A to-do's link to a comment is written with it, read back, and left alone by an
    /// agent's replacement of its own list.
    #[test]
    fn a_to_dos_comment_link_survives_a_read_and_a_mirror() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let link = CommentLink {
            file: "methods.md".into(),
            comment: 7,
        };
        let id = add_linked(
            root,
            "Fix the sample size",
            YOU,
            YOU,
            None,
            "",
            "> 24",
            Some(link.clone()),
        )
        .unwrap();
        record(
            root,
            &Event::Replace {
                at: 2,
                source: "claude:s".into(),
                owner: "Claude".into(),
                items: vec![Mirrored {
                    id: None,
                    number: None,
                    text: "Mine".into(),
                    state: State::Todo,
                    active: String::new(),
                }],
            },
        )
        .unwrap();
        let items = list(root);
        let item = items.iter().find(|item| item.id == id).unwrap();
        assert_eq!(item.comment, Some(link));
        let json = serde_json::to_value(item).unwrap();
        assert_eq!(json["comment"]["comment"], 7, "{json}");
    }

    /// The one pass over the list gives what asking each item in turn does.
    #[test]
    fn effective_states_agree_with_each_effective() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mixed = add(root, "Mixed", YOU, YOU, None, "").unwrap();
        add(root, "One", YOU, YOU, Some(&mixed), "").unwrap();
        let done = add(root, "Two", YOU, YOU, Some(&mixed), "").unwrap();
        set(root, &done, State::Done).unwrap();
        let all = add(root, "All", YOU, YOU, None, "").unwrap();
        let a = add(root, "Three", YOU, YOU, Some(&all), "").unwrap();
        set(root, &a, State::Done).unwrap();
        // A parent whose children are all under way is under way: the checkbox's rule.
        let going = add(root, "Going", YOU, YOU, None, "").unwrap();
        let b = add(root, "Four", YOU, YOU, Some(&going), "").unwrap();
        set(root, &b, State::Doing).unwrap();
        add(root, "Lone", YOU, YOU, None, "").unwrap();
        let items = list(root);
        let once = effective_states(&items);
        for (at, item) in items.iter().enumerate() {
            assert_eq!(once[at], effective(item, &items), "{}", item.text);
        }
        assert_eq!(
            once[items.iter().position(|i| i.text == "Mixed").unwrap()],
            State::Doing
        );
        assert_eq!(
            once[items.iter().position(|i| i.text == "All").unwrap()],
            State::Done
        );
        assert_eq!(
            once[items.iter().position(|i| i.text == "Going").unwrap()],
            State::Doing
        );
    }

    /// A parent's shown state is its children's, in `list --json` too: the stored one stays
    /// the log's last word on it, and `effective` is what the checkbox and the words show.
    #[test]
    fn a_parents_effective_state_is_its_childrens() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let parent = add(root, "Ship", YOU, YOU, None, "").unwrap();
        let one = add(root, "Notes", YOU, YOU, Some(&parent), "").unwrap();
        let two = add(root, "Checks", YOU, YOU, Some(&parent), "").unwrap();
        set(root, &one, State::Done).unwrap();
        set(root, &two, State::Done).unwrap();
        let items = list(root);
        let item = find(&items, &parent).unwrap();
        assert_eq!(item.state, State::Todo, "the log's own word on it");
        assert_eq!(item.effective, State::Done, "its children's");
        // Written to the log's own state, it shows that.
        set(root, &parent, State::Todo).unwrap();
        let items = list(root);
        assert_eq!(find(&items, &parent).unwrap().effective, State::Todo);
    }

    /// A child can't be written under a parent that's gone, nor under a child: the write is
    /// refused rather than left to come back at the top when the log is read.
    #[test]
    fn a_child_needs_a_parent_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let parent = add(root, "Ship", YOU, YOU, None, "").unwrap();
        let child = add(root, "Notes", YOU, YOU, Some(&parent), "").unwrap();
        let missing = add_with(root, "Orphan", YOU, YOU, Some("nope"), "", "");
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
        let under_child = add_with(root, "Deeper", YOU, YOU, Some(&child), "", "");
        assert_eq!(under_child.unwrap_err().kind(), io::ErrorKind::InvalidInput);
        let items = list(root);
        assert_eq!(items.len(), 2, "nothing written: {items:#?}");
        assert!(
            items
                .iter()
                .all(|item| item.text != "Orphan" && item.text != "Deeper")
        );
    }

    #[test]
    fn find_takes_an_id_a_unique_prefix_or_exact_words() {
        let items = vec![
            Item {
                id: "ab12".into(),
                number: 1,
                kept: true,
                text: "One".into(),
                active: String::new(),
                state: State::Todo,
                effective: State::Todo,
                owner: YOU.into(),
                source: YOU.into(),
                parent: None,
                description: String::new(),
                comment: None,
                priority: Priority::None,
                at: 1,
            },
            Item {
                id: "ab34".into(),
                number: 2,
                kept: true,
                text: "Two".into(),
                active: String::new(),
                state: State::Todo,
                effective: State::Todo,
                owner: YOU.into(),
                source: YOU.into(),
                parent: None,
                description: String::new(),
                comment: None,
                priority: Priority::None,
                at: 2,
            },
        ];
        assert_eq!(find(&items, "ab12").unwrap().text, "One");
        assert!(find(&items, "ab").is_none(), "a prefix of two names none");
        assert_eq!(find(&items, "Two").unwrap().id, "ab34");
        // The list shows an id as `#ab1`; pasted into a command, its hash is taken too.
        assert_eq!(find(&items, "#ab12").unwrap().text, "One");
        assert_eq!(find(&items, "#ab3").unwrap().text, "Two");
        assert!(find(&items, "three").is_none());
        // A number names its to-do, with its hash or without, before an id's letters.
        assert_eq!(find(&items, "2").unwrap().text, "Two");
        assert_eq!(find(&items, "#1").unwrap().text, "One");
        assert!(find(&items, "#3").is_none(), "no third number");
    }

    /// The events a Cellix from before numbers knew, as 0.18 and 0.19 wrote and read them,
    /// to read today's log the way one of them would.
    mod before_numbers {
        use serde::Deserialize;

        #[derive(Debug, Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case")]
        #[allow(dead_code)]
        pub enum Event {
            Add {
                at: u64,
                id: String,
                text: String,
                #[serde(default)]
                owner: String,
                #[serde(default)]
                source: String,
                #[serde(default)]
                parent: Option<String>,
                #[serde(default)]
                active: String,
                #[serde(default)]
                description: String,
            },
            Set {
                at: u64,
                id: String,
                state: String,
            },
            Group {
                at: u64,
                parent: String,
                state: String,
            },
            Edit {
                at: u64,
                id: String,
                text: String,
            },
            Active {
                at: u64,
                id: String,
                text: String,
            },
            Describe {
                at: u64,
                id: String,
                text: String,
            },
            Remove {
                at: u64,
                id: String,
            },
            Clear {
                at: u64,
            },
            Replace {
                at: u64,
                source: String,
                owner: String,
                items: Vec<Mirrored>,
            },
        }

        #[derive(Debug, Deserialize)]
        #[allow(dead_code)]
        pub struct Mirrored {
            #[serde(default)]
            pub id: Option<String>,
            pub text: String,
            pub state: String,
            #[serde(default)]
            pub active: String,
        }
    }

    /// A log from before numbers is numbered as it's read, in the order its items were made,
    /// sub-tasks from the same sequence, and the numbers are written back once. A removed
    /// one's number is retired, and a number another writer took first is given the next.
    #[test]
    fn numbers_are_given_in_order_kept_once_and_never_given_twice() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let folder = root.join(".cellix");
        fs::create_dir_all(&folder).unwrap();
        // The lines as 0.18 wrote them: no numbers, an agent's whole list among them.
        let old = [
            r#"{"kind":"add","at":1,"id":"a1","text":"Fix the sort","owner":"you","source":"you"}"#,
            r#"{"kind":"add","at":2,"id":"b2","text":"Read the code","owner":"you","source":"you","parent":"a1"}"#,
            r#"{"kind":"replace","at":3,"source":"claude:s","owner":"Claude Code","items":[{"id":"c3","text":"Run the tests","state":"todo"}]}"#,
            r#"{"kind":"add","at":4,"id":"d4","text":"Write the notes","owner":"you","source":"you"}"#,
            r#"{"kind":"remove","at":5,"id":"d4"}"#,
        ];
        fs::write(folder.join("todos.jsonl"), old.join("\n") + "\n").unwrap();
        let items = list(root);
        let numbers: Vec<(&str, u64, bool)> = items
            .iter()
            .map(|item| (item.id.as_str(), item.number, item.kept))
            .collect();
        assert_eq!(
            numbers,
            [("a1", 1, false), ("b2", 2, false), ("c3", 3, false)],
            "numbered in the order they were made, the removed fourth gone"
        );
        // Written back once: a second read has nothing to write.
        assert!(keep_numbers(root, &items).unwrap());
        let items = list(root);
        assert!(items.iter().all(|item| item.kept), "{items:#?}");
        assert!(
            !keep_numbers(root, &items).unwrap(),
            "nothing written twice"
        );
        let lines = fs::read_to_string(folder.join("todos.jsonl")).unwrap();
        assert_eq!(
            lines.lines().count(),
            old.len() + 1,
            "one line written back"
        );
        // The removed one's 4 stays retired: the next is 5, and a sub-task takes 6.
        let next = add(root, "Plan the release", YOU, YOU, None, "").unwrap();
        assert_eq!(number_of(root, &next), Some(5));
        let child = add(root, "Ask the team", YOU, YOU, Some(&next), "").unwrap();
        assert_eq!(number_of(root, &child), Some(6));
        // Two writers at once each saw 7 as next: the one read second gets the next free.
        let same = |id: &str| Event::Add {
            at: 9,
            id: id.into(),
            text: id.into(),
            owner: YOU.into(),
            source: YOU.into(),
            parent: None,
            active: String::new(),
            description: String::new(),
            comment: None,
            number: Some(7),
            priority: Priority::None,
        };
        record(root, &same("first")).unwrap();
        record(root, &same("second")).unwrap();
        let items = list(root);
        let number = |id: &str| find(&items, id).map(|item| item.number);
        assert_eq!((number("first"), number("second")), (Some(7), Some(8)));
        // An agent's new item takes the next number, and keeps it through its next list.
        let mirrored = |text: &str| Mirrored {
            id: None,
            number: None,
            text: text.into(),
            state: State::Todo,
            active: String::new(),
        };
        mirror(root, "codex:t", "Codex", &[mirrored("Check the build")], 10).unwrap();
        let built = |root: &Path| {
            list(root)
                .into_iter()
                .find(|item| item.text == "Check the build")
                .map(|item| (item.number, item.kept))
        };
        assert_eq!(built(root), Some((9, true)));
        mirror(
            root,
            "codex:t",
            "Codex",
            &[mirrored("Check the build"), mirrored("Tag it")],
            11,
        )
        .unwrap();
        assert_eq!(built(root), Some((9, true)));
        let items = list(root);
        assert_eq!(find(&items, "Tag it").map(|item| item.number), Some(10));
        // Read whole or a line at a time, the numbers agree.
        let events = load(root);
        let (whole, next) = replay(&events);
        let mut parts = Vec::new();
        let mut counter = 1;
        for event in &events {
            apply_to(&mut parts, &mut counter, std::slice::from_ref(event));
        }
        assert_eq!(parts, whole);
        assert_eq!((counter, next), (11, 11));
    }

    /// Today's log still loads in a Cellix from before numbers: the fields it doesn't know
    /// are passed over, and a line it doesn't know is skipped as any it can't read is.
    #[test]
    fn a_log_written_now_reads_in_a_cellix_from_before_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let parent = add(root, "Fix the sort", YOU, YOU, None, "").unwrap();
        add(root, "Read the code", YOU, YOU, Some(&parent), "").unwrap();
        let mirrored = Mirrored {
            id: None,
            number: None,
            text: "Run the tests".into(),
            state: State::Doing,
            active: "Running the tests".into(),
        };
        mirror(root, "claude:s", "Claude Code", &[mirrored], 3).unwrap();
        // A priority said with a new one, and one changed after: a Cellix from before passes
        // over the field and skips the line.
        let leak = New {
            text: "Fix the leak",
            owner: YOU,
            source: YOU,
            priority: Priority::Urgent,
            ..New::default()
        };
        add_new(root, leak).unwrap();
        prioritize(root, &parent, Priority::High).unwrap();
        // A line written back for an old item, as a read of an old log writes one.
        let old =
            r#"{"kind":"add","at":4,"id":"o4","text":"From before","owner":"you","source":"you"}"#;
        let path = root.join(".cellix").join("todos.jsonl");
        let mut text = fs::read_to_string(&path).unwrap();
        text.push_str(old);
        text.push('\n');
        fs::write(&path, &text).unwrap();
        assert!(keep_numbers(root, &list(root)).unwrap());
        let text = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].contains("\"number\":1"), "{}", lines[0]);
        let read: Vec<Option<before_numbers::Event>> = lines
            .iter()
            .map(|line| serde_json::from_str(line).ok())
            .collect();
        let known = read.iter().filter(|event| event.is_some()).count();
        assert_eq!(
            known,
            lines.len() - 2,
            "all but the priority's and the numbers' lines: {text}"
        );
        assert!(read.last().unwrap().is_none(), "the numbers' line skipped");
        let texts: Vec<&str> = read
            .iter()
            .flatten()
            .filter_map(|event| match event {
                before_numbers::Event::Add { text, .. } => Some(text.as_str()),
                before_numbers::Event::Replace { items, .. } => {
                    items.first().map(|item| item.text.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            [
                "Fix the sort",
                "Read the code",
                "Run the tests",
                "Fix the leak",
                "From before"
            ]
        );
        // And today's reader, of the same lines, has every number once, and the priorities.
        let items = list(root);
        let mut numbers: Vec<u64> = items.iter().map(|item| item.number).collect();
        numbers.sort_unstable();
        assert_eq!(numbers, [1, 2, 3, 4, 5]);
        let priority = |words: &str| find(&items, words).map(|item| item.priority);
        assert_eq!(priority("Fix the sort"), Some(Priority::High));
        assert_eq!(priority("Fix the leak"), Some(Priority::Urgent));
        assert_eq!(priority("Read the code"), Some(Priority::None));
        assert_eq!(Priority::parse("High"), Some(Priority::High));
        assert_eq!(Priority::parse("soon"), None);
        assert!(items.iter().all(|item| item.kept));
    }

    /// Who answers for a to-do changes with an `owner` line, kept as the log is read again,
    /// and an empty one says it's the person's.
    #[test]
    fn an_owner_set_later_is_kept_through_a_replay() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let id = add(root, "Export the ledger", YOU, YOU, None, "").unwrap();
        own(root, &id, "Claude Code 1").unwrap();
        let item = list(root).into_iter().find(|i| i.id == id).unwrap();
        assert_eq!(item.owner, "Claude Code 1");
        own(root, &id, " ").unwrap();
        let item = list(root).into_iter().find(|i| i.id == id).unwrap();
        assert_eq!(item.owner, YOU);
    }
}
