//! The server's end of the state route for programs (1.30): for one client, the programs in
//! the side pane it watches, the head it holds of each, and a hash of each numbered line it
//! was sent, so that a batch carries only lines whose content differs from the client's copy.
//! A line that changed and then scrolled into history before it was sent is sent again too:
//! every line held is compared, not only the screen's. A program no window watches sends
//! nothing. See `docs/plans/client-drawing.md` §8.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use cellix_core::pattern::Options;
use cellix_render::Bitmap;
use cellix_wire::BitmapHead;
use cellix_wire::ledger;
use cellix_wire::state::program::{Found, Head, Line, Placed, Row};
use cellix_wire::state::{Change, Lines, Object, ObjectId, Watch};

use cellix_wire::ServerMsg;

use crate::App;

/// What one client watches of a program.
#[derive(Debug, Default)]
struct Watched {
    generation: u32,
    /// Lines past the screen it keeps, as it scrolls back.
    interest: Vec<Lines>,
    /// Lines it asked for that haven't gone yet.
    need: Vec<Lines>,
    /// The head it holds, none until one is sent.
    head: Option<Head>,
    asked_at: Option<std::time::Instant>,
    edits_at: Option<std::time::Instant>,
    offered_at: Option<std::time::Instant>,
    /// A hash of each line it holds, by number.
    sent: HashMap<u32, u64>,
    /// The pictures it was last told of, none until they're sent.
    placed: Option<Vec<Placed>>,
    search: Option<Search>,
}

/// What its Find looks for in a program (1.107), and what it was last told was found.
#[derive(Debug)]
struct Search {
    query: String,
    options: Options,
    told: Option<(u32, Vec<Found>)>,
}

impl Watched {
    fn sent_head(&mut self, app: &App, head: &Head) {
        let before = self.head.as_ref().and_then(|h| h.conversation.as_ref());
        let next = head.conversation.as_ref();
        if before.and_then(|c| c.permission.as_ref()) != next.and_then(|c| c.permission.as_ref()) {
            self.asked_at = next
                .and_then(|c| c.permission.as_ref())
                .map(|_| app.state_clock());
        }
        if before.map(|c| &c.edits) != next.map(|c| &c.edits) {
            self.edits_at = next
                .filter(|c| !c.edits.is_empty())
                .map(|_| app.state_clock());
        }
        let offer = next.and_then(|c| c.send_without);
        if before.and_then(|c| c.send_without) != offer {
            self.offered_at = offer.map(|_| app.state_clock());
        }
        self.head = Some(head.clone());
    }

    /// Lets go of what the client no longer holds: lines outside what it keeps and the
    /// screen, and those it asks for again.
    fn forget(&mut self) {
        let screen = self.head.as_ref().map(screen);
        let (interest, need) = (&self.interest, &self.need);
        self.sent.retain(|at, _| {
            (screen.is_some_and(|s| s.contains(*at)) || interest.iter().any(|r| r.contains(*at)))
                && !need.iter().any(|n| n.contains(*at))
        });
    }
}

fn program_head(app: &App, session: &crate::dock::Session, minor: u16) -> Head {
    let mut head = session.program_head();
    if minor >= cellix_wire::state::REVIVE_SINCE {
        head.stopped = app.stopped_words(session).map(Box::new);
        head.asking = app.asking_words(session);
    }
    if minor >= cellix_wire::state::ACP_CONVERSATION_SINCE
        && let Some(tab) = &session.acp
    {
        let mut chat = tab.conversation();
        if minor >= cellix_wire::state::ACP_CONTROLS_SINCE {
            chat.controls = Some(tab.controls(session.restarts));
        }
        if minor >= cellix_wire::state::ACP_PERMISSION_SINCE {
            chat.permission = app.acp_permission(tab);
        }
        if minor >= cellix_wire::state::ACP_EDITS_SINCE {
            chat.edits = tab.recent_edits(chat.entries.len());
        }
        if minor >= cellix_wire::state::ACP_CHECKPOINT_SINCE {
            chat.send_without = tab.checkpoint_offer();
        }
        head.conversation = Some(Box::new(chat));
    }
    head
}

/// The programs one state client watches.
#[derive(Debug, Default)]
pub(super) struct ProgramLink {
    /// Its client reads programs (1.30 and after).
    on: bool,
    minor: u16,
    watched: HashMap<ObjectId, Watched>,
    /// The size each program's area in its window last asked for, given it while this
    /// window sizes the programs.
    pub sizes: HashMap<ObjectId, (u16, u16)>,
    /// What Find found and what its programs copied for it, to go in the next batch.
    pub pending: Vec<Change>,
    /// The bitmaps its client holds, through the frame route's ledger, within its budget
    /// for pictures; the bitmaps to send before the next batch, and those to let go of.
    bitmaps: ledger::Sent,
    budget: usize,
    heads: Vec<BitmapHead>,
    forget: Vec<u64>,
}

/// Bytes of pictures a state window holds at most: the frame route's budget for its link,
/// and in tests a small one, to find a picture past it.
fn picture_budget(link: cellix_wire::Link) -> usize {
    if cfg!(test) {
        64 << 10
    } else if link == cellix_wire::Link::Remote {
        ledger::REMOTE_BUDGET
    } else {
        ledger::LOCAL_BUDGET
    }
}

fn screen(head: &Head) -> Lines {
    Lines::new(head.base, head.base.saturating_add(u32::from(head.rows)))
}

fn numbered(head: &Head) -> Lines {
    Lines::new(head.base.saturating_sub(head.history), screen(head).end)
}

/// A program's pictures by line number, for a client watching it: the bitmap of each in its
/// view (the screen and the lines it keeps) goes in `named`, to be sent if it doesn't hold
/// it, and one bigger than the client's whole budget says so in its place instead.
fn pictures(
    session: &crate::dock::Session,
    watched: &Watched,
    head: &Head,
    budget: usize,
    named: &mut Vec<Bitmap>,
) -> Vec<Placed> {
    let screen = screen(head);
    let shown = |p: &Placed| {
        let lines = Lines::new(p.line, p.line.saturating_add(p.rows.ceil().max(1.0) as u32));
        let meets = |r: &Lines| lines.start < r.end && r.start < lines.end;
        meets(&screen) || watched.interest.iter().any(meets)
    };
    (session.numbered_pictures().into_iter())
        .map(|(mut placed, bitmap)| {
            let bytes = bitmap.pixels.len();
            if bytes > budget {
                let mib = bytes.div_ceil(1 << 20);
                placed.withheld = Some(format!("Picture too big to show here ({mib} MiB)"));
            } else if shown(&placed) {
                named.push(bitmap);
            }
            placed
        })
        .collect()
}

fn hash(row: &Row) -> u64 {
    let mut hasher = DefaultHasher::new();
    row.hash(&mut hasher);
    hasher.finish()
}

/// Roughly what a row takes on the wire, for a batch's budget.
fn size(row: &Row) -> usize {
    (row.spans.iter())
        .map(|s| s.text.len() + 16 + s.style.link.as_ref().map_or(0, String::len))
        .sum::<usize>()
        + 8
}

impl ProgramLink {
    pub fn new(on: bool, minor: u16, link: cellix_wire::Link) -> Self {
        let budget = picture_budget(link);
        Self {
            on,
            minor,
            bitmaps: ledger::Sent::with_budget(budget),
            budget,
            ..Self::default()
        }
    }

    /// The bitmaps to let go of and to send before the next batch, as messages.
    pub fn take_bitmaps(&mut self) -> Vec<ServerMsg> {
        let forget = std::mem::take(&mut self.forget);
        let forget = (!forget.is_empty()).then_some(ServerMsg::ForgetBitmaps(forget));
        (forget.into_iter())
            .chain(self.heads.drain(..).map(ServerMsg::Bitmap))
            .collect()
    }

    pub fn on(&self) -> bool {
        self.on
    }

    /// The controls this connection actually received for this program.
    pub fn conversation(
        &self,
        id: ObjectId,
        press: &cellix_wire::state::program::AcpPress,
    ) -> Option<(
        &cellix_wire::state::program::Conversation,
        Option<std::time::Instant>,
    )> {
        let watched = self.watched.get(&id)?;
        Some((
            watched.head.as_ref()?.conversation.as_deref()?,
            match press {
                cellix_wire::state::program::AcpPress::Review { .. } => watched.edits_at,
                cellix_wire::state::program::AcpPress::SendWithout { .. } => watched.offered_at,
                _ => watched.asked_at,
            },
        ))
    }

    /// The card over a stopped program, as this connection was sent it.
    pub fn stopped(&self, id: ObjectId) -> Option<&cellix_wire::state::program::Stopped> {
        self.watched.get(&id)?.head.as_ref()?.stopped.as_deref()
    }

    /// The programs it watches.
    pub fn watching(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.watched.keys().copied()
    }

    pub fn owed(&self) -> bool {
        (self.watched.values()).any(|w| !w.need.is_empty() || w.placed.is_none())
            || !self.pending.is_empty()
    }

    /// Its client can look through a program with the file's switches.
    pub fn searches(&self) -> bool {
        self.on && self.minor >= cellix_wire::state::PROGRAM_SEARCH_SINCE
    }

    /// Looks for `query` in a program it watches, now and each time that prints; for nothing,
    /// stops. False for one it doesn't watch.
    pub fn search(&mut self, id: ObjectId, query: String, options: Options) -> bool {
        let Some(watched) = self.watched.get_mut(&id) else {
            return false;
        };
        let told = None;
        let was = watched.search.take();
        if !query.is_empty() {
            watched.search = Some(Search {
                query,
                options,
                told,
            });
        } else if was.is_some() {
            // Its marks go with it.
            let (epoch, found) = (watched.head.as_ref().map_or(0, |h| h.epoch), Vec::new());
            self.pending.push(Change::Found { id, epoch, found });
        }
        true
    }

    /// Takes a watch of a program, one of `programs`; false if it isn't one, for the
    /// documents to take. The screen goes whatever the ranges say; an empty list of them
    /// lets go of the program.
    pub fn watch(&mut self, programs: &[ObjectId], watch: &Watch) -> bool {
        if !self.on || !programs.contains(&watch.id) {
            return false;
        }
        if watch.ranges.is_empty() {
            self.watched.remove(&watch.id);
            return true;
        }
        let watched = self.watched.entry(watch.id).or_default();
        if watch.generation < watched.generation {
            return true;
        }
        watched.generation = watch.generation;
        watched.interest = (watch.ranges.iter())
            .filter(|r| !r.is_empty())
            .copied()
            .collect();
        watched.need = (watch.need.iter())
            .filter(|r| !r.is_empty())
            .copied()
            .collect();
        watched.forget();
        true
    }

    /// Every program it watches, whole, for a snapshot.
    pub fn objects(&mut self, app: &App, budget: &mut usize) -> Vec<Object> {
        let mut out = Vec::new();
        let mut gone = Vec::new();
        for (id, watched) in &mut self.watched {
            let Some(session) = app.state_session(*id) else {
                gone.push(*id);
                continue;
            };
            let head = program_head(app, session, self.minor);
            let reach = numbered(&head);
            watched.sent.clear();
            // Its pictures go in the batch after, with their bitmaps before it.
            watched.placed = None;
            // What it kept of an older numbering isn't these lines.
            if watched.head.as_ref().is_some_and(|h| h.epoch != head.epoch) {
                watched.interest.clear();
            }
            watched.need = (watched.interest.iter())
                .map(|r| Lines::new(r.start.max(reach.start), r.end.min(reach.end)))
                .filter(|r| !r.is_empty())
                .collect();
            watched.sent_head(app, &head);
            let lines = lines(session, watched, &head, budget);
            out.push(Object::Program {
                id: *id,
                head,
                generation: watched.generation,
                lines,
            });
        }
        for id in gone {
            self.watched.remove(&id);
        }
        out
    }

    /// What changed in the programs it watches since the last batch: a head that changed,
    /// then the lines that differ from the client's copy and those it asked for.
    pub fn changes(&mut self, app: &App, budget: &mut usize) -> Vec<Change> {
        let mut out = Vec::new();
        let mut named: Vec<Bitmap> = Vec::new();
        let (mut gone, mut searched) = (Vec::new(), Vec::new());
        for (id, watched) in &mut self.watched {
            let Some(session) = app.state_session(*id) else {
                gone.push(*id);
                out.push(Change::Gone(*id));
                continue;
            };
            let head = program_head(app, session, self.minor);
            let printed = watched.head.as_ref() != Some(&head);
            if printed {
                if watched.head.as_ref().is_none_or(|h| h.epoch != head.epoch) {
                    // The client lets go of all it held: the screen goes again, and it asks
                    // for more by the new numbers.
                    watched.sent.clear();
                    watched.interest.clear();
                    watched.need.clear();
                }
                watched.sent_head(app, &head);
                watched.forget();
                out.push(Change::Program {
                    id: *id,
                    head: head.clone(),
                });
            }
            let lines = lines(session, watched, &head, budget);
            let lines_empty = lines.is_empty();
            if !lines_empty {
                out.push(Change::Lines {
                    id: *id,
                    generation: watched.generation,
                    lines,
                });
            }
            // Looked through again as it prints, as the editor's Find does. Words that can't be
            // read as a pattern find nothing, which the window says.
            if let Some(search) = &mut watched.search
                && (search.told.is_none() || printed || !lines_empty)
            {
                let found = app
                    .state_program_find(*id, &search.query, search.options)
                    .unwrap_or((head.epoch, Vec::new()));
                if search.told.as_ref() != Some(&found) {
                    searched.push(Change::Found {
                        id: *id,
                        epoch: found.0,
                        found: found.1.clone(),
                    });
                    search.told = Some(found);
                }
            }
            let placed = pictures(session, watched, &head, self.budget, &mut named);
            if watched.placed.as_ref() != Some(&placed) {
                watched.placed = Some(placed.clone());
                out.push(Change::Pictures { id: *id, placed });
            }
        }
        for id in gone {
            self.watched.remove(&id);
        }
        // Every bitmap shown in a watched program's view is named at once, so the ledger
        // lets go of the one shown longest ago and none of these.
        self.heads.extend(self.bitmaps.name(named.iter()));
        self.forget.extend(self.bitmaps.take_forget());
        // After the heads, so a match is read in the numbering it came with.
        out.append(&mut searched);
        out.append(&mut self.pending);
        out
    }
}

/// The lines of a program the client lacks or holds otherwise: the screen's and those it
/// holds that changed, then those it asked for while `budget` lasts.
fn lines(
    session: &crate::dock::Session,
    watched: &mut Watched,
    head: &Head,
    budget: &mut usize,
) -> Vec<Line> {
    let reach = numbered(head);
    watched.sent.retain(|at, _| reach.contains(*at));
    let mut out = Vec::new();
    let mut looked = HashSet::new();
    let send = |at: u32, watched: &mut Watched, out: &mut Vec<Line>| -> usize {
        let Some(row) = session.row(at) else {
            return 0;
        };
        let hashed = hash(&row);
        if watched.sent.get(&at) == Some(&hashed) {
            return 0;
        }
        watched.sent.insert(at, hashed);
        let spent = size(&row);
        out.push(Line { at, row });
        spent
    };
    let held: Vec<u32> = watched.sent.keys().copied().collect();
    for at in (screen(head).start..screen(head).end).chain(held) {
        if looked.insert(at) {
            let spent = send(at, watched, &mut out);
            *budget = budget.saturating_sub(spent);
        }
    }
    let mut left = Vec::new();
    for range in std::mem::take(&mut watched.need) {
        let range = Lines::new(range.start.max(reach.start), range.end.min(reach.end));
        let mut at = range.start;
        while at < range.end && *budget > 0 {
            if looked.insert(at) {
                let spent = send(at, watched, &mut out);
                *budget = budget.saturating_sub(spent);
            }
            at += 1;
        }
        if at < range.end {
            left.push(Lines::new(at, range.end));
        }
    }
    watched.need = left;
    out.sort_by_key(|l| l.at);
    out
}
