//! The terminal's answers to Cellix's questions, told from keys whenever they come.
//!
//! The questions (`detect.rs`) are answered on the input the keys come on, and an answer that
//! comes after its wait has run out is read by the loop like anything else. crossterm makes keys
//! of what it doesn't know: the background's answer became Alt+], a key for each character of
//! `11;rgb:1010/1111/1414`, and Alt+\, and was typed into the open file. Device attributes, the
//! cell size and the modes' reports it swallows whole, but where a read ends just after an
//! answer's ESC it hands over an Esc and then the rest as keys. And where a wait ran out partway
//! through an answer, the rest of it comes with nothing to say what it is.
//!
//! So everything read goes through `Replies`, which knows the shape of every answer Cellix's
//! questions can bring and drops them wherever they arrive. What may be the start of one is held
//! until it's clear, and given back as it was when it isn't one. A wait that ran out says how far
//! it had read into an answer (`owed`), so the rest of it is known for what it is.
//!
//! One answer can come inside another that was cut: the cell's size is asked while the colour's
//! answer is still to end. An ESC inside an answer may start one, which is read apart while the
//! first is kept waiting (`Reading`), and that goes on where it was once the other has ended.
//!
//! Once an answer's body has begun, it's one for certain. What's typed or pressed in the midst of
//! it goes past it, and ends it no more than another answer does. It has its time, though
//! (`ABANDONED`): an answer whose end is lost would have what's typed from then on.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long after a question's wait ran out its answers may still come. In that time an Esc,
/// or an Alt+] or Alt+_ standing alone, is held a moment in case an answer's rest follows it.
pub const LATE: Duration = Duration::from_secs(10);

/// How long what may start an answer waits for its next byte, while one may come.
pub const PATIENCE: Duration = Duration::from_millis(100);
/// How long after it began an answer may still end, whatever comes in that time. Then what's there
/// to read already is looked through once more for its end, as a program that was busy finds all of
/// it late, and without one it's given up: all of that is input.
pub const ABANDONED: Duration = Duration::from_secs(2);
/// The most units other than an answer's bytes, such as the mouse's, that are looked through so.
const PASSING: usize = 64;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// The longest an OSC answer's body runs: `rgb:ffff/ffff/ffff` is 18 bytes.
const OSC_BODY: u16 = 64;
/// The longest a graphics answer's body runs, as an error that names a file.
const APC_BODY: u16 = 1024;
/// The most parameter bytes an answer's CSI has.
pub(crate) const CSI_LONG: u8 = 48;
/// How the answers past ESC begin: the background's, `ESC ] 11 ;`, and the graphics', `ESC _ G
/// i =`, which always carries the id it was asked with.
const OSC_START: &[u8] = b"11;";
const APC_START: &[u8] = b"Gi=";

/// How far into an answer the bytes so far are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    /// An ESC, which starts every answer.
    Esc,
    /// `ESC ]` and so many bytes of `11;`.
    Osc(u8),
    /// `ESC _` and so many bytes of `Gi=`.
    Apc(u8),
    /// `ESC [` and so many parameter bytes of an answer: device attributes (`? 62 ; 22 c`), a
    /// mode's report (`? 1016 ; 2 $ y`), keyboard flags (`? 1 u`), or a size (`6 ; 37 ; 17 t`).
    /// Or what nobody asked, that the system went dark or light (`? 997 ; 1 n`), of which so many
    /// bytes past the `?` are as they'd be.
    Csi {
        private: bool,
        dollar: bool,
        len: u8,
        theme: u8,
    },
    /// The rest of a CSI whose start a wait read: up to its final byte, whatever it is. How much
    /// of it that was, counted as there.
    CsiTail {
        private: bool,
        dollar: bool,
        len: u8,
    },
    /// An OSC's or APC's body, so long, up to `ESC \` or BEL, and whether an ESC just came.
    Body { osc: bool, len: u16, esc: bool },
    /// Behind a body that was whole as an ESC came: the answer is taken as ended, and the rest of
    /// its end may still come.
    Tail,
}

/// What a byte comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// No answer under way: it's input.
    Pass,
    /// It may be an answer's start.
    Hold,
    /// It's an answer's, as is all that's held.
    Drop,
    /// What's held, and this, isn't an answer after all.
    Miss,
    /// The answer under way ended before this, which is taken again from the start.
    Over,
}

impl State {
    fn step(&mut self, byte: u8) -> Step {
        let (next, step) = match *self {
            State::Idle if byte == ESC => (State::Esc, Step::Hold),
            State::Idle => (State::Idle, Step::Pass),
            State::Esc => match byte {
                b']' => (State::Osc(0), Step::Hold),
                b'_' => (State::Apc(0), Step::Hold),
                b'[' => (
                    State::Csi {
                        private: false,
                        dollar: false,
                        len: 0,
                        theme: 0,
                    },
                    Step::Hold,
                ),
                _ => (State::Idle, Step::Miss),
            },
            State::Tail => match byte {
                b'\\' | BEL => (State::Idle, Step::Drop),
                _ => (*self, Step::Drop),
            },
            State::Osc(n) => started(true, n, byte),
            State::Apc(n) => started(false, n, byte),
            State::Csi {
                private,
                dollar,
                len,
                theme,
            } => csi(private, dollar, len, theme, byte),
            State::CsiTail {
                private,
                dollar,
                len,
            } => csi_tail(private, dollar, len, byte),
            State::Body { esc: true, .. } => match byte {
                b'\\' => (State::Idle, Step::Drop),
                ESC => (*self, Step::Drop),
                _ => (State::Idle, Step::Over),
            },
            State::Body { osc, len, .. } => match byte {
                ESC => (
                    State::Body {
                        osc,
                        len,
                        esc: true,
                    },
                    Step::Drop,
                ),
                BEL => (State::Idle, Step::Drop),
                0x20..=0x7e if len < if osc { OSC_BODY } else { APC_BODY } => (
                    State::Body {
                        osc,
                        len: len + 1,
                        esc: false,
                    },
                    Step::Drop,
                ),
                _ => (State::Idle, Step::Over),
            },
        };
        *self = next;
        step
    }

    /// Whether an answer that stands so may go on with this byte alone.
    fn fits(self, byte: u8) -> bool {
        match self {
            State::Body { osc: true, .. } => {
                byte.is_ascii_hexdigit() || matches!(byte, b'/' | b':' | b'r' | b'g' | BEL)
            }
            State::Body { osc: false, .. } => matches!(byte, 0x20..=0x7e | BEL),
            State::Tail => byte == BEL,
            _ => false,
        }
    }
}

/// Whether a body is all of what an answer says, so that an ESC behind it is its end's: a colour
/// with its parts, each as long as the others, or a graphics answer's `OK`. An error's words can
/// go on after any of them, so of those there's no telling.
fn says_all(osc: bool, said: &[u8]) -> bool {
    let Ok(said) = std::str::from_utf8(said) else {
        return false;
    };
    if !osc {
        return said.split_once(';').is_some_and(|(_, word)| word == "OK");
    }
    let hex = |digits: &str| digits.bytes().all(|byte| byte.is_ascii_hexdigit());
    if let Some(digits) = said.strip_prefix('#') {
        return matches!(digits.len(), 6 | 12) && hex(digits);
    }
    let Some((kind, parts)) = said.split_once(':') else {
        return false;
    };
    let count = match kind {
        "rgb" => 3,
        "rgba" => 4,
        _ => return false,
    };
    let parts: Vec<&str> = parts.split('/').collect();
    let long = parts[0].len();
    parts.len() == count
        && (1..=4).contains(&long)
        && parts.iter().all(|part| part.len() == long && hex(part))
}

/// The next byte of an OSC's or APC's start: once it's all there, it's an answer's body.
fn started(osc: bool, n: u8, byte: u8) -> (State, Step) {
    let start = if osc { OSC_START } else { APC_START };
    let at = usize::from(n);
    if start.get(at) != Some(&byte) {
        (State::Idle, Step::Miss)
    } else if at + 1 == start.len() {
        (
            State::Body {
                osc,
                len: 0,
                esc: false,
            },
            Step::Drop,
        )
    } else if osc {
        (State::Osc(n + 1), Step::Hold)
    } else {
        (State::Apc(n + 1), Step::Hold)
    }
}

/// The next byte of a CSI that may be an answer, held until its final byte says it is one.
fn csi(private: bool, dollar: bool, len: u8, theme: u8, byte: u8) -> (State, Step) {
    let goes_on = match theme {
        0..=3 => b"997;"[usize::from(theme)] == byte,
        _ => theme == 4 && matches!(byte, b'1' | b'2'),
    };
    // Only where each byte since the `?` has been one of its own.
    let theme = theme + u8::from(private && len == theme + 1 && goes_on);
    let more = |private, dollar| {
        (
            State::Csi {
                private,
                dollar,
                len: len + 1,
                theme,
            },
            Step::Hold,
        )
    };
    let done = (State::Idle, Step::Drop);
    // The `?` isn't one of them, nor is what ends them: as the crossterm fork counts.
    let numbers = len - u8::from(private);
    let room = numbers < CSI_LONG && !dollar;
    match byte {
        b'?' if len == 0 => more(true, false),
        b'0'..=b'9' if room => more(private, false),
        b';' if room && numbers > 0 => more(private, false),
        b'$' if private && len > 1 && !dollar => more(true, true),
        b'y' if dollar => done,
        b'c' | b'u' if private && len > 1 && !dollar => done,
        b'n' if theme == 5 && len == 6 => done,
        b't' if !private && len > 0 && !dollar => done,
        _ => (State::Idle, Step::Miss),
    }
}

/// The next byte of a CSI whose start a wait read. The `?` and the `$` aren't among its numbers.
fn csi_tail(private: bool, dollar: bool, len: u8, byte: u8) -> (State, Step) {
    let more = |private, dollar, len| {
        let state = State::CsiTail {
            private,
            dollar,
            len,
        };
        (state, Step::Drop)
    };
    let numbers = len - u8::from(private);
    match byte {
        b'?' if len == 0 => more(true, false, 1),
        b'$' if !dollar => more(private, true, len),
        0x20..=0x3f if numbers < CSI_LONG && !dollar => more(private, false, len + 1),
        0x40..=0x7e => (State::Idle, Step::Drop),
        _ => (State::Idle, Step::Over),
    }
}

/// How deep answers may stand inside each other, an ESC that may be one's start among them.
const INSIDE: usize = 6;

/// What the crossterm fork made out about a key as it read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// It's of a report's start that turned out to be none, or had its time: typed for certain.
    pub refused: bool,
    /// It's the second of two ESC bytes read at once, which are one press of Esc, unless the
    /// first ended an answer.
    pub second: bool,
}

/// A unit with the bytes it stands for.
struct Item<T> {
    /// None of one that a wait read, before the loop.
    unit: Option<T>,
    bytes: Option<Vec<u8>>,
    marks: Marks,
    /// It was an answer's end, or its first byte: whatever comes of it, it's no key.
    used: bool,
}

impl<T> Item<T> {
    fn starts_with_esc(&self) -> bool {
        self.bytes.as_deref().and_then(<[u8]>::first) == Some(&ESC)
    }
}

/// What may be an answer, or is one, as far as it has been read.
struct Reading<T> {
    state: State,
    /// Units held while they may start an answer.
    held: Vec<Item<T>>,
    /// It started in a wait, which read its start: nothing of it is held to give back if it turns
    /// out not to be one.
    seeded: bool,
    /// Since when it's an answer for certain: its body's first byte, or the end of that wait.
    begun: Option<Instant>,
    /// An ESC read in its body was given as a key, since its time was up. It may have been the
    /// end's all the same: a `\` right behind it is.
    loose: bool,
    /// What its body has said so far.
    said: Vec<u8>,
    /// The ESC that came as its body was whole. Till when that's a key after all, if its whole end
    /// comes behind it: only as long as nothing was given since.
    ended_by: Option<Item<T>>,
    pressed: Option<Instant>,
    /// That ESC has been used up, since something else came behind it: the next is a key.
    spent: bool,
}

impl<T> Default for Reading<T> {
    fn default() -> Self {
        Self {
            state: State::Idle,
            held: Vec::new(),
            seeded: false,
            begun: None,
            loose: false,
            said: Vec::new(),
            ended_by: None,
            pressed: None,
            spent: false,
        }
    }
}

impl<T> Reading<T> {
    fn expired(&self, now: Instant) -> bool {
        self.begun
            .is_some_and(|begun| begun + crate::waits(ABANDONED) <= now)
    }

    /// What waits behind an answer's bytes held here, which are dropped: they're no key.
    fn passed(&mut self) -> impl Iterator<Item = Item<T>> + use<T> {
        let held = std::mem::take(&mut self.held).into_iter();
        held.filter(|item| item.bytes.is_none())
    }

    /// These have gone on as input. A key among them came where its end's rest would have, so
    /// there's none; and an ESC that seemed to start another answer was its end's after all.
    fn gone_by(&mut self, items: &[Item<T>]) {
        self.pressed = None;
        let key = |item: &Item<T>| item.bytes.as_deref().is_some_and(|bytes| bytes != [ESC]);
        let ruled_out = self.ended_by.is_some() && items.iter().any(key);
        if self.state == State::Tail && (ruled_out || items.iter().any(|item| item.used)) {
            self.ended_by = None;
            self.spent = true;
        }
    }

    fn colours(&self) -> bool {
        matches!(self.state, State::Body { osc: true, .. })
    }
}

/// An answer about the cell's size that came in pieces and was put together here. Whole, the
/// crossterm fork tells it itself; cut after its ESC, it came as keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// So wide and so high.
    CellSize(u16, u16),
    DeviceAttributes,
}

impl Answer {
    /// What a whole CSI says, if it's one of these.
    fn of(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x1b[?") && bytes.ends_with(b"c") {
            return Some(Self::DeviceAttributes);
        }
        let said = bytes.strip_prefix(b"\x1b[6;")?.strip_suffix(b"t")?;
        let (height, width) = std::str::from_utf8(said).ok()?.split_once(';')?;
        Some(Self::CellSize(width.parse().ok()?, height.parse().ok()?))
    }
}

/// Drops the terminal's answers from what's read. A unit is what's read at once (a key event
/// for the loop, a byte in a test) with the bytes it stands for: Alt+] is `ESC ]`, Ctrl+G is
/// BEL. Units that stand for none, such as clicks, are nobody's answer, and end none.
pub struct Replies<T> {
    top: Reading<T>,
    /// The answers that one stands inside of, the outermost first.
    outside: Vec<Reading<T>>,
    /// Read past an answer's time, till it's told whether that one ends in it.
    late: Vec<Item<T>>,
    /// The answers that ended whole, by when they began.
    whole: Vec<Instant>,
    /// When a byte was last held, and until when all that's held may be, as it was then. Nothing
    /// that waits behind it moves that, nor does a later question.
    held_at: Option<(Instant, Instant)>,
    /// Until when answers may still come, after a wait that ran out.
    owed: Option<Instant>,
    /// A question the loop asked of the background's colour, not answered yet: until when what
    /// may start its answer is held for the rest, and until when it may still come.
    asked: Option<(Instant, Instant)>,
    /// The same of a cell's size, and the device attributes asked with it.
    asked_cell: Option<(Instant, Instant)>,
    /// What the last units completed of those.
    answers: VecDeque<Answer>,
    /// The background's answer read so far, from its start.
    colour: Option<Vec<u8>>,
    /// The last background answer read whole, as `rgb:…`.
    background: Option<Vec<u8>>,
}

impl<T> Default for Replies<T> {
    fn default() -> Self {
        Self {
            top: Reading::default(),
            outside: Vec::new(),
            late: Vec::new(),
            whole: Vec::new(),
            held_at: None,
            owed: None,
            asked: None,
            asked_cell: None,
            answers: VecDeque::new(),
            colour: None,
            background: None,
        }
    }
}

/// What goes on as input: a press of Esc read as two ESC bytes is one.
fn given<T>(items: Vec<Item<T>>) -> Vec<T> {
    let items = items.into_iter();
    let items = items.filter(|item| !item.marks.second && !item.used);
    items.filter_map(|item| item.unit).collect()
}

impl<T> Replies<T> {
    /// Takes one unit, read at `now`, and gives back those that are input, in order: none while
    /// it may still be an answer's start, and what was held with it once it isn't.
    pub fn take(&mut self, unit: T, bytes: Option<&[u8]>, marks: Marks, now: Instant) -> Vec<T> {
        self.whole.clear();
        let bytes = bytes.map(<[u8]>::to_vec);
        let used = false;
        let item = Item {
            unit: Some(unit),
            bytes,
            marks,
            used,
        };
        if self.late.is_empty() && !self.readings().any(|one| one.expired(now)) {
            return given(self.item(item, now));
        }
        self.late.push(item);
        if self.looked_through(now) {
            self.settle(now)
        } else {
            Vec::new()
        }
    }

    /// Nothing more is there to read, or enough was looked through: an answer whose time is up
    /// ends in what came since, or it's given up, and what came is input.
    pub fn settle(&mut self, now: Instant) -> Vec<T> {
        if self.late.is_empty() && !self.readings().any(|one| one.expired(now)) {
            return Vec::new();
        }
        let late = std::mem::take(&mut self.late);
        let mut trial = self.trial();
        for item in &late {
            let (bytes, marks) = (item.bytes.clone(), item.marks);
            let (unit, used) = (None, item.used);
            let item = Item {
                unit,
                bytes,
                marks,
                used,
            };
            trial.item(item, now);
        }
        let lost = |one: &Reading<T>| {
            one.expired(now) && one.begun.is_some_and(|begun| !trial.whole.contains(&begun))
        };
        let mut passed = Vec::new();
        for one in self.outside.iter_mut().chain([&mut self.top]) {
            if lost(one) {
                passed.extend(one.passed());
            }
        }
        let mut colour_lost = false;
        self.outside.retain(|one| {
            let lost = lost(one);
            colour_lost |= lost && one.colours();
            !lost
        });
        if lost(&self.top) {
            colour_lost |= self.top.colours();
            self.top = self.outside.pop().unwrap_or_default();
        }
        if colour_lost {
            self.colour = None;
        }
        let mut out = passed;
        for item in late {
            out.extend(self.item(item, now));
        }
        given(out)
    }

    /// Whether as much has come since an answer's time was up as its rest could take.
    fn looked_through(&self, now: Instant) -> bool {
        let graphics = |one: &Reading<T>| {
            one.expired(now) && matches!(one.state, State::Body { osc: false, .. })
        };
        let body = if self.readings().any(graphics) {
            APC_BODY
        } else {
            OSC_BODY
        };
        let bytes = self.late.iter().filter(|item| item.bytes.is_some()).count();
        // Its end is two bytes more.
        bytes > usize::from(body) + 2 || self.late.len() - bytes >= PASSING
    }

    /// As far as this has read, for a try: nothing it does counts.
    fn trial(&self) -> Replies<()> {
        let bare = |item: &Item<T>| Item {
            unit: None,
            bytes: item.bytes.clone(),
            marks: item.marks,
            used: item.used,
        };
        let copy = |one: &Reading<T>| Reading {
            state: one.state,
            held: one.held.iter().map(bare).collect(),
            seeded: one.seeded,
            begun: one.begun,
            loose: one.loose,
            said: one.said.clone(),
            ended_by: one.ended_by.as_ref().map(bare),
            pressed: one.pressed,
            spent: one.spent,
        };
        Replies {
            top: copy(&self.top),
            outside: self.outside.iter().map(copy).collect(),
            ..Replies::default()
        }
    }

    fn readings(&self) -> impl Iterator<Item = &Reading<T>> {
        self.outside.iter().chain([&self.top])
    }

    /// Whether an answer has begun for certain, and hasn't ended.
    pub fn certain(&self) -> bool {
        self.readings().any(|one| one.begun.is_some())
    }

    fn item(&mut self, mut item: Item<T>, now: Instant) -> Vec<Item<T>> {
        // The first of the two ended an answer: this one is the press, a refused report's as well.
        if self.top.ended_by.is_some() {
            item.marks.second = false;
        }
        if item.marks.refused {
            return self.refused(item);
        }
        let mut out = self.let_go(now);
        // With something waiting behind it, what's held has no more time than it had: not by its
        // own next byte, nor where it's looked at again.
        let first = self.held_at.filter(|_| self.passing());
        let mut queue = VecDeque::from([item]);
        while let Some(mut item) = queue.pop_front() {
            // As above, where the one before it was held with it.
            if self.top.ended_by.is_some() {
                item.marks.second = false;
            }
            let Some(bytes) = &item.bytes else {
                // Past an answer it goes at once. Behind what may still be keys it waits with
                // them while an answer may come, till their time is up (`let_go`).
                if self.undecided() && !(self.waiting(now) && !self.held_yet(now).is_zero()) {
                    out.append(&mut self.flush());
                }
                self.give(vec![item], &mut out);
                continue;
            };
            if self.ended_by_an_esc(bytes, now) {
                self.top.ended_by = Some(item);
                continue;
            }
            let (step, lone) = self.read(bytes, &mut out, now);
            match step {
                Step::Pass => self.give(vec![item], &mut out),
                Step::Hold => {
                    let asked = self.asked.into_iter().chain(self.asked_cell);
                    let until = asked.map(|(until, _)| until).max();
                    let next = now + crate::waits(PATIENCE);
                    self.held_at = Some((now, until.map_or(next, |until| until.max(next))));
                    self.top.held.push(item);
                }
                Step::Drop => {
                    let ended = self.top.state == State::Idle;
                    // Nor does one count of which a wait read the ESC alone: it answers what was
                    // asked before the loop, and would settle what the loop asks.
                    let all_here = self.top.held.iter().all(|one| one.unit.is_some());
                    if ended && !self.top.seeded && all_here {
                        let held = self.top.held.iter().filter_map(|one| one.bytes.as_deref());
                        let whole: Vec<u8> = held.chain([&bytes[..]]).flatten().copied().collect();
                        self.answers.extend(Answer::of(&whole));
                    }
                    let mut held = std::mem::take(&mut self.top.held);
                    held.retain(|one| one.bytes.is_none());
                    if ended {
                        self.whole.extend(self.top.begun);
                        self.top = self.outside.pop().unwrap_or_default();
                    }
                    self.give(held, &mut out);
                }
                Step::Miss if self.top.seeded => {
                    // None of what's held was that answer's, whose start was read in a wait.
                    self.top.seeded = false;
                    self.top.begun = None;
                    let mut again: VecDeque<_> = self.above().into();
                    // The ESC it began with was the end's of what it stood in, if that had said
                    // all: one end uses up one.
                    if self.top.state == State::Tail && self.top.ended_by.is_none() {
                        self.top.spent = true;
                    }
                    again.push_back(item);
                    again.append(&mut queue);
                    queue = again;
                }
                Step::Miss if self.outside.iter().any(|one| one.begun.is_some()) => {
                    // It came in the midst of an answer, which goes on: it's what was typed there.
                    let mut above = self.above();
                    let one = matches!(bytes[..], [byte] if self.top.state.fits(byte));
                    let esc = |one: &Item<T>| one.bytes.as_deref().is_none_or(|one| one == [ESC]);
                    if lone && one && above.iter().all(esc) {
                        // An Esc by itself, or more of them, and the answer's next byte.
                        self.give(above, &mut out);
                        queue.push_front(item);
                        continue;
                    }
                    above.push(item);
                    if above.iter().filter(|one| one.starts_with_esc()).count() > 1
                        && self.ends_with(&above[..1])
                    {
                        above.remove(0);
                        for one in &mut above {
                            one.marks.second = false;
                        }
                    }
                    self.give(above, &mut out);
                }
                Step::Miss => {
                    // The first can't start an answer; what came after it is looked at again.
                    let mut again: VecDeque<_> = self.above().into();
                    again.push_back(item);
                    self.give(again.pop_front().into_iter().collect(), &mut out);
                    again.append(&mut queue);
                    queue = again;
                }
                Step::Over => {
                    // What that stood inside of isn't an answer either, unless it's one for
                    // certain: its start is looked at again without it.
                    self.top = Reading::default();
                    let mut again: VecDeque<_> = self.above().into();
                    again.push_back(item);
                    again.append(&mut queue);
                    queue = again;
                }
            }
        }
        if first.is_some() && self.passing() {
            self.held_at = first;
        }
        out
    }

    /// These are input. They go on at once, unless something read before them is still held: then
    /// right behind that, and nothing is looked for in them any more.
    fn give(&mut self, items: Vec<Item<T>>, out: &mut Vec<Item<T>>) {
        if items.is_empty() {
            return;
        }
        for one in self.outside.iter_mut().chain([&mut self.top]) {
            one.gone_by(&items);
        }
        let readings = self.outside.iter_mut().chain([&mut self.top]);
        let mut held = readings.filter(|one| !one.held.is_empty());
        match held.next_back() {
            Some(last) => last.held.extend(items.into_iter().map(|item| Item {
                bytes: None,
                ..item
            })),
            None => out.extend(items),
        }
    }

    /// A key of a report that was refused where it was read: with what's held before it, it's
    /// typed. An answer that it came in the midst of goes on.
    fn refused(&mut self, mut item: Item<T>) -> Vec<Item<T>> {
        let mut out = Vec::new();
        if self.top.begun.is_none() && self.top.state != State::Idle {
            out = self.above();
        }
        if item.starts_with_esc() && self.ends_with(&out) {
            out.clear();
            item.marks.second = false;
        }
        out.push(item);
        let mut given = Vec::new();
        self.give(out, &mut given);
        given
    }

    /// Whether this, with another ESC behind it, was the start of the end of the answer it stood
    /// in, which then waits for the rest of that.
    fn ends_with(&mut self, typed: &[Item<T>]) -> bool {
        let [
            Item {
                bytes: Some(one), ..
            },
        ] = typed
        else {
            return false;
        };
        match &mut self.top.state {
            State::Body { esc, .. } if !*esc && one[..] == [ESC] => {
                *esc = true;
                true
            }
            _ => false,
        }
    }

    /// Everything that's held above the innermost answer that's one for certain, which goes on;
    /// all of it where there's none.
    fn above(&mut self) -> Vec<Item<T>> {
        let certain = |one: &Reading<T>| one.begun.is_some();
        let (goes_on, above) = match self.outside.iter().rposition(certain) {
            Some(at) => {
                let above = self.outside.split_off(at + 1);
                (self.outside.pop().unwrap_or_default(), above)
            }
            None => (Reading::default(), std::mem::take(&mut self.outside)),
        };
        let top = std::mem::replace(&mut self.top, goes_on);
        let above = above.into_iter().chain([top]);
        above.flat_map(|one| one.held).collect()
    }

    /// Whether these bytes are an ESC behind a body that says all: its end's, never a key. The
    /// answer is taken as ended there, however late the rest of that comes, or if it doesn't.
    fn ended_by_an_esc(&mut self, bytes: &[u8], now: Instant) -> bool {
        // Of one that has ended so, and whose ESC was another answer's. One end uses up one.
        let to_come = self.top.ended_by.is_none() && !self.top.spent;
        if self.top.state == State::Tail && to_come && bytes == [ESC] {
            self.top.pressed = Some(now + crate::waits(PATIENCE));
            return true;
        }
        let State::Body {
            osc, esc: false, ..
        } = self.top.state
        else {
            return false;
        };
        if bytes != [ESC] || !says_all(osc, &self.top.said) {
            return false;
        }
        if osc {
            self.background = self.colour.take().or(self.background.take());
            self.asked = None;
        }
        self.whole.extend(self.top.begun);
        self.top.state = State::Tail;
        self.top.pressed = Some(now + crate::waits(PATIENCE));
        true
    }

    /// The same where an answer has ended so (`State::Tail`): a `\` right behind that ESC is the
    /// rest of its end. A whole end says that the ESC was pressed. And what can follow one in an
    /// answer's start may be another's. Behind a key a `\` is still that end's, once: a terminal
    /// that sent the one sends the other. Whether they're input for certain.
    fn behind_an_end(&mut self, bytes: &[u8], out: &mut Vec<Item<T>>, now: Instant) -> bool {
        match bytes {
            b"\x1b\\" | b"\x07" => {
                if self.top.pressed.is_some_and(|until| now <= until)
                    && let Some(esc) = self.top.ended_by.take()
                {
                    self.give(vec![esc], out);
                }
            }
            b"\\" if self.top.spent || self.top.ended_by.is_some() => {}
            b"[" | b"]" | b"_" if self.top.ended_by.is_some() => {
                let mut held = Vec::from_iter(self.top.ended_by.take());
                held[0].used = true;
                let start = Reading {
                    state: State::Esc,
                    held,
                    ..Reading::default()
                };
                let ended = std::mem::replace(&mut self.top, start);
                self.outside.push(ended);
            }
            [ESC, ..] => {}
            _ => {
                self.top.spent |= self.top.ended_by.take().is_some();
                return true;
            }
        }
        false
    }

    /// One unit's bytes, and whether an ESC by itself was held before the last of them: an ESC
    /// inside an answer may start another, or end the one it's in.
    fn read(&mut self, bytes: &[u8], out: &mut Vec<Item<T>>, now: Instant) -> (Step, bool) {
        if matches!(bytes, b"\\" | b"\x1b\\")
            && self.top.state == State::Esc
            && let Some(at) = (self.outside.iter()).rposition(|one| one.begun.is_some())
            && matches!(self.outside[at].state, State::Body { .. } | State::Tail)
            && (self.outside[at + 1..].iter()).all(|one| one.state == State::Esc)
        {
            // The end of that, which was cut after its ESC. Each other ESC there was a key.
            let mut typed = self.above();
            // One that a wait read isn't there.
            if bytes == b"\\" && self.top.ended_by.is_none() && !typed.is_empty() {
                typed.remove(0);
            }
            for one in &mut typed {
                one.marks.second = false;
            }
            self.give(typed, out);
            if let State::Body { esc, .. } = &mut self.top.state {
                *esc = true;
            }
            return self.feed(b"\\", now);
        }
        if std::mem::take(&mut self.top.loose)
            && bytes == b"\\"
            && let State::Body { esc, .. } = &mut self.top.state
        {
            *esc = true;
        }
        if self.top.state == State::Tail && self.behind_an_end(bytes, out, now) {
            return (Step::Pass, false);
        }
        let inside = match self.top.state {
            State::Idle | State::CsiTail { .. } => false,
            State::Body { .. } | State::Tail => bytes != b"\x1b\\",
            // Of one whose start a wait read, there's nothing to give back.
            _ => !self.top.seeded,
        };
        if inside && bytes.first() == Some(&ESC) && self.outside.len() < INSIDE {
            self.outside.push(std::mem::take(&mut self.top));
        }
        let (step, lone) = self.feed(bytes, now);
        // One question of a kind is out at a time, so a second such answer means that the first
        // one's rest is lost.
        let same = |one: &Reading<T>| {
            matches!(
                (self.top.state, one.state),
                (State::Osc(0), State::Osc(_) | State::Body { osc: true, .. })
                    | (
                        State::Apc(0),
                        State::Apc(_) | State::Body { osc: false, .. }
                    )
            )
        };
        if step == Step::Hold
            && let Some(at) = self.outside.iter().position(same)
        {
            if !matches!(self.outside[at].state, State::Body { .. }) {
                self.top.state = State::Idle;
                return (Step::Miss, lone);
            }
            if self.outside.remove(at).colours() {
                self.colour = None;
            }
        }
        (step, lone)
    }

    fn feed(&mut self, bytes: &[u8], now: Instant) -> (Step, bool) {
        let (mut step, mut lone) = (Step::Pass, false);
        for &byte in bytes {
            let before = self.top.state;
            lone = before == State::Esc;
            step = self.top.state.step(byte);
            if matches!(before, State::Body { .. })
                && matches!(self.top.state, State::Body { esc: false, .. })
                && step == Step::Drop
            {
                self.top.said.push(byte);
            }
            match (before, self.top.state, step) {
                (State::Osc(_) | State::Apc(_), State::Body { osc, .. }, _) => {
                    // Of one that a wait began, that was its time's start.
                    self.top.begun.get_or_insert(now);
                    if osc {
                        self.colour = Some(Vec::new());
                    }
                }
                (State::Body { osc: true, .. }, State::Body { esc: false, .. }, Step::Drop) => {
                    if let Some(colour) = &mut self.colour {
                        colour.push(byte);
                    }
                }
                (State::Body { osc: true, .. }, State::Idle, Step::Drop) => {
                    self.background = self.colour.take().or(self.background.take());
                    self.asked = None;
                }
                (State::Body { osc: true, .. }, _, Step::Over) => self.colour = None,
                _ => {}
            }
            if matches!(step, Step::Miss | Step::Over) {
                break;
            }
        }
        (step, lone)
    }

    /// No more input came: what's held wasn't an answer's start after all, and goes on as it
    /// was. Not where a wait read the start: the rest of that answer is still to come. Nor where
    /// an answer's body has begun, inside or outside of it: that's one for certain, and what's
    /// held may end it or have its rest still to come, as long as it has (`quiet`).
    pub fn release(&mut self) -> Vec<T> {
        if self.certain() || !self.holding() {
            return Vec::new();
        }
        given(self.above())
    }

    /// When an answer that has begun is given up, if it hasn't ended: whoever waits for input has
    /// to look then (`settle`), as nothing more may come.
    pub fn ends_by(&self) -> Option<Instant> {
        let begun = self.readings().filter_map(|one| one.begun).min();
        begun.map(|begun| begun + crate::waits(ABANDONED))
    }

    /// Whether an answer's time was up and what has come since is looked through for its end.
    pub fn late(&self) -> bool {
        !self.late.is_empty()
    }

    /// Whether something is held that, with answers owed, may be an answer's start, so more is
    /// worth waiting a moment for before what's held is given back.
    pub fn waiting(&self, now: Instant) -> bool {
        let asked = self.asked.into_iter().chain(self.asked_cell);
        let mut may_come = self.owed.into_iter().chain(asked.map(|(_, gone)| gone));
        self.holding() && (self.certain() || may_come.any(|until| now < until))
    }

    /// Whether something is held that may be keys, or an answer's start or its end.
    pub fn undecided(&self) -> bool {
        self.readings().any(|one| !one.held.is_empty())
    }

    /// With nothing there to read: what's undecided, and all behind it, once its time is up. The
    /// answers that have begun go on.
    pub fn quiet(&mut self, now: Instant) -> Vec<T> {
        if self.undecided() && self.held_yet(now).is_zero() {
            given(self.flush())
        } else {
            Vec::new()
        }
    }

    /// All that's undecided, in the order it came.
    fn flush(&mut self) -> Vec<Item<T>> {
        let mut out = Vec::new();
        let mut begun: Vec<Reading<T>> = Vec::new();
        let top = std::mem::take(&mut self.top);
        for mut one in self.outside.drain(..).chain([top]) {
            if one.begun.is_some() {
                // Of an answer that a wait read the start of, this is more: it goes on.
                out.extend(one.passed());
                begun.push(one);
                continue;
            }
            if one.state == State::Esc
                && let Some(last) = begun.last_mut()
            {
                last.loose = matches!(last.state, State::Body { .. });
            }
            out.extend(one.held);
        }
        for one in &mut begun {
            one.gone_by(&out);
        }
        self.top = begun.pop().unwrap_or_default();
        self.outside = begun;
        out
    }

    /// The loop has asked for the background's colour. What may start its answer, an Esc alone
    /// as well, is held till `until`, however the answer is cut: a wait for it took it so too.
    pub fn asked(&mut self, until: Instant) {
        self.asked = Some((until, until + LATE));
    }

    /// The same of a cell's size. An answer cut after its ESC was typed otherwise, and nobody
    /// heard it.
    pub fn asked_cell(&mut self, until: Instant) {
        self.asked_cell = Some((until, until + LATE));
    }

    /// All that was asked of the cell has come.
    pub fn cell_heard(&mut self) {
        self.asked_cell = None;
    }

    /// The answers the unit just taken completed, one a call, which go where that unit was: after
    /// what `take` gave back for it.
    pub fn take_answer(&mut self) -> Option<Answer> {
        self.answers.pop_front()
    }

    /// How long what's held is held for those answers yet.
    pub fn held_for(&self, now: Instant) -> Duration {
        let asked = self.asked.into_iter().chain(self.asked_cell);
        let until = asked.map(|(until, _)| until).max();
        let until = until.filter(|_| self.holding());
        until.map_or(Duration::ZERO, |until| until.saturating_duration_since(now))
    }

    /// How long what's held waits yet for its next byte: a moment from its last one, or as long as
    /// what was asked by then has, if that ends later and isn't answered.
    pub fn held_yet(&self, now: Instant) -> Duration {
        let Some((at, until)) = self.held_at.filter(|_| self.holding()) else {
            return Duration::ZERO;
        };
        let patience = crate::waits(PATIENCE);
        let next = (at + patience).saturating_duration_since(now);
        let next = next.min(patience).max(self.held_for(now));
        next.min(until.saturating_duration_since(now))
    }

    /// Whether something that's no byte, such as a click or Enter, waits behind what may be an
    /// answer's start.
    pub fn passing(&self) -> bool {
        let mut held = self.readings().flat_map(|one| &one.held);
        held.any(|item| item.bytes.is_none())
    }

    /// Once its time is up, what may have been an answer's start and what waits behind it, in
    /// order, though more is there to read: for whoever takes something past this.
    pub fn overdue(&mut self, now: Instant) -> Vec<T> {
        given(self.let_go(now))
    }

    fn let_go(&mut self, now: Instant) -> Vec<Item<T>> {
        if self.passing() && self.held_yet(now).is_zero() {
            self.flush()
        } else {
            Vec::new()
        }
    }

    /// Whether an answer has begun and hasn't ended, though nothing of it is held any more, while
    /// its rest may still come.
    pub fn underway(&self, now: Instant) -> bool {
        let asked = self.asked.map(|(_, gone)| gone);
        let mut may_come = self.owed.into_iter().chain(asked);
        self.top.state != State::Idle && may_come.any(|until| now < until)
    }

    /// Whether anything is held, owed or not.
    pub fn holding(&self) -> bool {
        !self.late.is_empty() || self.readings().any(|one| !one.held.is_empty())
    }

    /// Takes what a wait left owing: answers that may still come, and how far into one it
    /// read, so the rest of that one is dropped too.
    pub fn owe(&mut self, owed: Owed) {
        self.owed = Some(self.owed.map_or(owed.until, |was| was.max(owed.until)));
        if self.top.state != State::Idle || !self.late.is_empty() {
            return;
        }
        for (depth, seed) in (0..).zip(owed.seeds) {
            let ended_by = seed.ended.then(|| Item {
                unit: None,
                bytes: Some(vec![ESC]),
                marks: Marks::default(),
                used: true,
            });
            self.outside.push(Reading {
                state: seed.state,
                seeded: true,
                // Told apart by when they began.
                begun: Some(owed.until - LATE + Duration::from_nanos(depth)),
                said: seed.said,
                ended_by,
                spent: seed.spent,
                ..Reading::default()
            });
        }
        self.top = self.outside.pop().unwrap_or_default();
    }

    /// The background colour the last answer read whole said, as `rgb:…`, once.
    pub fn take_background(&mut self) -> Option<Vec<u8>> {
        self.background.take()
    }
}

/// What a wait left owing: its answers may still come, and it may have read partway into one.
#[derive(Debug)]
pub struct Owed {
    seeds: Vec<Seed>,
    until: Instant,
}

/// How far into an answer a wait read: what its body had said by then, and whether its end's ESC
/// was read behind all of that, or used up. Without those the loop can't tell that ESC from a key.
#[derive(Debug, PartialEq, Eq)]
struct Seed {
    state: State,
    said: Vec<u8>,
    ended: bool,
    spent: bool,
}

impl Owed {
    /// What a wait that began at `began`, and read this, leaves to the loop.
    pub fn after(read: &[u8], began: Instant) -> Self {
        let mut wait = Read::default();
        wait.feed(read);
        Self {
            seeds: wait.seeds(),
            until: began + LATE,
        }
    }
}

/// What the waits have left owing, until the loop takes it, and until when answers may come.
struct Owing {
    until: Option<Instant>,
    fresh: Option<Owed>,
}

static OWING: Mutex<Owing> = Mutex::new(Owing {
    until: None,
    fresh: None,
});

/// What the questions' waits have left owing since this was last asked, if anything.
pub fn owed() -> Option<Owed> {
    OWING.lock().ok()?.fresh.take()
}

/// Whether an earlier question's answers may still come, so a wait now may read them.
#[cfg(unix)]
pub(crate) fn owing(now: Instant) -> bool {
    OWING
        .lock()
        .is_ok_and(|owing| owing.until.is_some_and(|until| now < until))
}

/// A wait that ran out, or that may have read an earlier question's answers for its own:
/// answers may still come, and `read` says how far into one it got.
#[cfg(unix)]
pub(crate) fn owe(read: &Read) {
    let Ok(mut owing) = OWING.lock() else {
        return;
    };
    let until = Instant::now() + LATE;
    owing.until = Some(until);
    owing.fresh = Some(Owed {
        seeds: read.seeds(),
        until,
    });
}

/// What a wait read, followed byte by byte, to know whether it ended partway into an answer.
#[derive(Default)]
pub(crate) struct Read {
    replies: Replies<()>,
    /// When it began: however long it took, nothing of it is given up.
    began: Option<Instant>,
}

impl Read {
    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        let began = *self.began.get_or_insert_with(Instant::now);
        for &byte in bytes {
            let marks = Marks::default();
            self.replies.take((), Some(&[byte]), marks, began);
        }
    }

    /// Where the bytes read so far end: inside an answer, and how far, with those it stands
    /// inside of, the outermost first. A CSI read in a wait is one, whatever it is, so its rest
    /// goes up to its final byte. An ESC with another start behind it was a key, which the wait
    /// took.
    fn seeds(&self) -> Vec<Seed> {
        let outside = self.replies.outside.iter();
        let outside = outside.filter(|one| one.state != State::Esc);
        let readings = outside.chain([&self.replies.top]);
        let readings = readings.filter(|one| one.state != State::Idle);
        let seeds = readings.map(|one| Seed {
            state: match one.state {
                State::Csi {
                    private,
                    dollar,
                    len,
                    ..
                } => State::CsiTail {
                    private,
                    dollar,
                    len,
                },
                state => state,
            },
            said: one.said.clone(),
            ended: one.ended_by.is_some(),
            spent: one.spent,
        });
        seeds.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken(replies: &mut Replies<u8>, byte: u8) -> Vec<u8> {
        replies.take(byte, Some(&[byte]), Marks::default(), Instant::now())
    }

    /// Filters a byte stream read in `reads`, each byte a unit, as the loop would: nothing
    /// given back between reads, which come before the loop's patience runs out.
    fn filtered(replies: &mut Replies<u8>, reads: &[&[u8]]) -> Vec<u8> {
        let mut out = Vec::new();
        for read in reads {
            for &byte in *read {
                out.extend(taken(replies, byte));
            }
        }
        out
    }

    /// The same once no more comes.
    fn whole(reads: &[&[u8]]) -> Vec<u8> {
        let mut replies = Replies::default();
        let mut out = filtered(&mut replies, reads);
        out.extend(replies.release());
        out
    }

    /// Every answer Cellix's questions can bring, ended each way it can end, as terminals,
    /// tmux and Zellij send them.
    const ANSWERS: [&[u8]; 12] = [
        b"\x1b]11;rgb:1010/1111/1414\x1b\\",
        b"\x1b]11;rgb:ffff/fefe/fdfd\x07",
        b"\x1b]11;rgba:0000/0000/0000/ffff\x1b\\",
        b"\x1b[?62;22c",
        b"\x1b[?1;2c",
        b"\x1b[6;37;17t",
        b"\x1b[4;888;1394t",
        b"\x1b[?1016;2$y",
        b"\x1b[?5522;0$y",
        b"\x1b[?1u",
        b"\x1b_Gi=31;OK\x1b\\",
        b"\x1b_Gi=32;EINVAL:refused, no file at /tmp/x\x1b\\",
    ];

    /// A cell's size and the attributes behind it are told, in whichever pieces they come, each
    /// with the unit that ends it. Another size and another report are nobody's answer.
    #[test]
    fn an_answer_about_the_cell_in_pieces_is_told() {
        let mut replies = Replies::default();
        let mut told = Vec::new();
        let said = b"a\x1b[6;40;21tb\x1b[?62;22c\x1b[4;888;1394t\x1b[?1016;2$y\x1b[6;99999;1tc";
        for (at, byte) in said.iter().enumerate() {
            let given = taken(&mut replies, *byte);
            // The `c` that ends the attributes is theirs, and the last one is typed.
            let typed = matches!(at, 0 | 11) || at == said.len() - 1;
            assert_eq!(given, if typed { vec![*byte] } else { vec![] }, "{at}");
            told.extend(replies.take_answer().map(|answer| (at, answer)));
        }
        let size = Answer::CellSize(21, 40);
        assert_eq!(told, [(10, size), (20, Answer::DeviceAttributes)]);
    }

    /// The pieces of a stream as the loop has them: a byte a key, or an ESC with what came right
    /// behind it as one, with Alt. `paused` for longer than what's held is kept between them where
    /// an answer's body has begun, which is certain to be one.
    fn in_pieces(
        pieces: &[&[u8]],
        alt: bool,
        paused: bool,
    ) -> (Vec<u8>, Replies<Vec<u8>>, Vec<Answer>) {
        let mut replies = Replies::default();
        let (mut out, mut told) = (Vec::new(), Vec::new());
        for piece in pieces {
            let mut at = 0;
            while at < piece.len() {
                let two = alt
                    && piece[at] == ESC
                    && matches!(piece.get(at + 1), Some(b']' | b'_' | b'\\'));
                let unit = piece[at..at + 1 + usize::from(two)].to_vec();
                at += unit.len();
                let (marks, now) = (Marks::default(), Instant::now());
                out.extend(replies.take(unit.clone(), Some(&unit), marks, now));
                told.extend(replies.take_answer());
            }
            if paused && replies.certain() {
                out.extend(replies.release());
            }
        }
        out.extend(replies.release());
        (out.concat(), replies, told)
    }

    /// Every answer cut at every byte inside every other cut at every byte: both are whole, each
    /// about the cell is told, the inner first, and nothing but what's typed round them is typed.
    /// Two of the colour's, or of the graphics', don't stand inside each other: one is asked at a
    /// time (codex-review on ca13ba8eb, 2).
    #[test]
    fn an_answer_cut_inside_a_cut_answer_is_whole_and_so_is_that() {
        let theme: &[u8] = b"\x1b[?997;1n";
        let answers: Vec<&[u8]> = ANSWERS.into_iter().chain([theme]).collect();
        let tells = |answer: &[u8]| match answer {
            [ESC, b'[', b'6', ..] => Some(Answer::CellSize(17, 37)),
            [ESC, b'[', b'?', .., b'c'] => Some(Answer::DeviceAttributes),
            _ => None,
        };
        let colour = |answer: &[u8]| {
            let said = answer.strip_prefix(b"\x1b]11;")?;
            let said = said
                .strip_suffix(b"\x07")
                .or(said.strip_suffix(b"\x1b\\"))?;
            Some(said.to_vec())
        };
        for outer in &answers {
            for inner in &answers {
                if outer[1] == inner[1] && outer[1] != b'[' {
                    continue;
                }
                let wanted: Vec<_> = tells(inner).into_iter().chain(tells(outer)).collect();
                let heard = colour(outer).or(colour(inner));
                for cut in 1..outer.len() {
                    let (start, end) = outer.split_at(cut);
                    for within in 1..=inner.len() {
                        let (first, rest) = inner.split_at(within);
                        let pieces: [&[u8]; 6] = [b"a", start, first, rest, end, b"b"];
                        for (alt, paused) in [(false, false), (false, true), (true, true)] {
                            let (typed, mut replies, told) = in_pieces(&pieces, alt, paused);
                            let what = || {
                                let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
                                let pieces = pieces.map(text);
                                format!("{pieces:?}, alt {alt}, paused {paused}")
                            };
                            assert_eq!(typed, b"ab", "{}", what());
                            assert_eq!(told, wanted, "{}", what());
                            assert_eq!(replies.take_background(), heard, "{}", what());
                            assert!(replies.top.state == State::Idle && !replies.holding());
                            assert!(replies.outside.is_empty(), "{}", what());
                        }
                    }
                }
            }
        }
    }

    /// Keys typed inside a cut answer come out in order, with what of the answer turns out to be
    /// none; and an answer whose rest is lost is over with the next of its kind.
    #[test]
    fn what_stands_inside_an_answer_and_is_none_is_typed() {
        for typed in [
            b"\x1b[6;4\x1bx".as_slice(),
            b"\x1b]1\x1b]1x",
            b"\x1b\x1b\x1b\x1b\x1b\x1b\x1b\x1b\x1bx",
            b"\x1b[?62;\x1b[A",
        ] {
            assert_eq!(in_pieces(&[typed], false, false).0, typed);
        }
        assert_eq!(
            in_pieces(&[b"\x1b]11;rgb:ff\x1b", b"x"], false, true).0,
            b"\x1bx"
        );
        let twice: [&[u8]; 1] = [b"\x1b]11;rgb:10\x1b]11;rgb:1/2/3\x07y"];
        let (typed, mut replies, _) = in_pieces(&twice, false, false);
        assert_eq!(typed, b"y");
        assert_eq!(
            replies.take_background().as_deref(),
            Some(b"rgb:1/2/3".as_slice())
        );
        // Refused where it was read, it's keys at once, and the colour it came in goes on.
        let mut replies = Replies::default();
        assert!(filtered(&mut replies, &[b"\x1b]11;rgb:1/"]).is_empty());
        let refused = Marks {
            refused: true,
            second: false,
        };
        for &byte in b"\x1b[?2" {
            let given = replies.take(byte, Some(&[byte]), refused, Instant::now());
            assert_eq!(given, [byte]);
        }
        assert!(filtered(&mut replies, &[b"2/3\x07"]).is_empty());
        assert_eq!(
            replies.take_background().as_deref(),
            Some(b"rgb:1/2/3".as_slice())
        );
    }

    /// An answer's body is let run so far and no further: a colour's 64 bytes, and a graphics
    /// answer's 1024. What comes past that is typed.
    #[test]
    fn an_answers_body_has_its_most() {
        for (start, most) in [(b"\x1b]11;", 64), (b"\x1b_Gi=", 1024)] {
            let body = vec![b'f'; most];
            assert_eq!(whole(&[start, &body, b"\x07x"]), b"x", "{most}");
            assert_eq!(whole(&[start, &body, b"fx"]), b"fx", "{most}");
        }
    }

    /// An answer has 2 s from its body's first byte, which nothing renews. Then what's there is
    /// looked through for its end, as much as that could take and no more, and given as it came
    /// without one. What passes by is no end, and is looked through 64 times at most.
    #[test]
    fn an_answer_past_its_time_is_given_up() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let begun = |first: &[u8]| {
            let mut replies = Replies::default();
            for &byte in first {
                let given = replies.take(byte, Some(&[byte]), Marks::default(), start);
                assert!(given.is_empty());
            }
            assert_eq!(replies.ends_by(), Some(at(2000)));
            replies
        };
        let plain = Marks::default();
        for (first, most) in [(b"\x1b]11;", 64), (b"\x1b_Gi=", 1024)] {
            // Within it nothing ends it, whatever comes; and none of that moves its time.
            let mut replies = begun(first);
            for ms in (0..2000).step_by(50) {
                assert_eq!(replies.take(b'm', None, plain, at(ms)), b"m");
                assert!(replies.settle(at(ms)).is_empty());
            }
            assert!(replies.take(b'1', Some(b"1"), plain, at(1999)).is_empty());
            assert_eq!(replies.ends_by(), Some(at(2000)));
            // Bytes that never stop.
            for n in 1..=most + 3 {
                let given = replies.take(b'2', Some(b"2"), plain, at(2000));
                let whole = if n == most + 3 { n } else { 0 };
                assert_eq!(given.len(), whole, "{n} of {most}");
            }
            assert_eq!((replies.ends_by(), replies.holding()), (None, false));
            assert_eq!(replies.take(b'3', Some(b"3"), plain, at(2001)), b"3");
            // A mouse that never rests, a key among it.
            let mut replies = begun(first);
            let mut given = Vec::new();
            for n in 0..PASSING {
                assert!(given.is_empty(), "{n}");
                given.extend(replies.take(b'm', None, plain, at(2000)));
                if n == 9 {
                    given.extend(replies.take(b'x', Some(b"x"), plain, at(2000)));
                }
            }
            assert_eq!(given.len(), PASSING + 1);
            assert_eq!(given[10], b'x');
            assert_eq!(replies.ends_by(), None);
            // All of it there already, with a move before its end and a key behind it.
            let mut replies = begun(first);
            for (unit, bytes) in [(b'1', Some(b"1")), (b'm', None), (7, Some(b"\x07"))] {
                let bytes = bytes.map(|bytes| &bytes[..]);
                assert!(replies.take(unit, bytes, plain, at(9000)).is_empty());
            }
            assert!(replies.take(b'x', Some(b"x"), plain, at(9000)).is_empty());
            assert_eq!(replies.settle(at(9000)), b"mx");
            // With nothing there, an Esc held in the midst of it is a key.
            let mut replies = begun(first);
            assert!(replies.take(ESC, Some(&[ESC]), plain, at(10)).is_empty());
            assert!(replies.release().is_empty(), "it may be the end's");
            assert!(replies.settle(at(2000)).is_empty());
            assert_eq!(replies.release(), [ESC]);
        }
        // Kept waiting while another comes inside it, its time goes on.
        let mut replies = begun(b"\x1b]11;1");
        for &byte in b"\x1b_Gi=3" {
            assert!((replies.take(byte, Some(&[byte]), plain, at(1500))).is_empty());
        }
        assert_eq!(replies.ends_by(), Some(at(2000)));
        assert!(replies.settle(at(2000)).is_empty());
        assert_eq!(replies.ends_by(), Some(at(3500)), "the other's own");
        assert!(replies.take(7, Some(&[7]), plain, at(2001)).is_empty());
        assert_eq!(replies.take(b'x', Some(b"x"), plain, at(2002)), b"x");
        assert_eq!(replies.take_background(), None);
    }

    /// A click or the wheel waits for nothing but an Esc before it, and for that only while an
    /// answer may come: as long as the Esc does, however many more come behind it.
    #[test]
    fn the_wheel_waits_for_nothing_but_an_esc_before_it() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let plain = Marks::default();
        // Nothing is to come: the Esc is a key by now.
        let mut replies = Replies::default();
        assert!(replies.take(ESC, Some(&[ESC]), plain, start).is_empty());
        assert_eq!(replies.take(b'w', None, plain, start), [ESC, b'w']);
        // Pressed at once after the question, and late in its time.
        for (esc, until) in [(0, 250), (200, 300)] {
            let mut replies = Replies::default();
            replies.asked(at(250));
            assert_eq!(replies.take(b'w', None, plain, at(esc)), b"w", "by itself");
            assert!(replies.take(ESC, Some(&[ESC]), plain, at(esc)).is_empty());
            let mut given = Vec::new();
            let mut ms = esc;
            while given.is_empty() {
                ms += 5;
                assert!(ms <= until, "held for the wheel behind it");
                given = replies.take(b'w', None, plain, at(ms));
            }
            assert_eq!(ms, until);
            let turned = usize::try_from((until - esc) / 5).unwrap();
            assert_eq!(given, [vec![ESC], vec![b'w'; turned]].concat());
            assert_eq!(replies.take(b'w', None, plain, at(ms + 1)), b"w");
        }
    }

    /// What waits behind an Esc has it no longer held, whatever comes: neither more of the same,
    /// nor bytes that go on with it, nor another question.
    #[test]
    fn an_undecided_start_has_one_end() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let plain = Marks::default();
        let begun = || {
            let mut replies = Replies::default();
            replies.asked(at(250));
            assert!(replies.take(ESC, Some(&[ESC]), plain, at(60)).is_empty());
            assert!(replies.take(b'w', None, plain, at(70)).is_empty());
            replies
        };
        let mut replies = begun();
        replies.asked_cell(at(490));
        assert_eq!(replies.held_yet(at(240)), Duration::from_millis(10));
        assert!(replies.overdue(at(249)).is_empty());
        assert_eq!(replies.overdue(at(250)), [ESC, b'w']);
        assert!(!replies.holding());
        // The start of a size's answer, a byte at a time.
        let mut replies = begun();
        assert!(replies.take(b'[', Some(b"["), plain, at(150)).is_empty());
        assert!(replies.take(b'6', Some(b"6"), plain, at(240)).is_empty());
        assert_eq!(replies.take(b';', Some(b";"), plain, at(251)), b"\x1bw[6;");
        // With nothing behind it, its rest is heard though it was read late.
        let mut replies = Replies::default();
        replies.asked_cell(at(250));
        assert!(replies.take(ESC, Some(&[ESC]), plain, at(60)).is_empty());
        for &byte in b"[6;37;17t" {
            assert!(replies.take(byte, Some(&[byte]), plain, at(700)).is_empty());
        }
        assert_eq!(replies.take_answer(), Some(Answer::CellSize(17, 37)));
    }

    /// Nothing that has come is overtaken, and nothing waits past its first deadline, whatever
    /// comes behind it: keys, clicks and answers cut anywhere, inside each other or with their
    /// ends lost, at random. Both are looked at with each unit that's given. A click has till the
    /// question's end, or 100 ms. So has a byte, but from the last one that came.
    #[test]
    fn nothing_is_overtaken_or_waits_past_its_time() {
        const ASKED: u64 = 250;
        let seed = std::env::var("CELLIX_SEED").map_or(1, |seed| seed.parse().unwrap());
        let answers: [&[u8]; 5] = [
            b"\x1b]11;rgb:1010/1111/1414\x1b\\",
            b"\x1b]11;rgb:10/11/14\x07",
            b"\x1b_Gi=31;OK\x1b\\",
            b"\x1b[?62;22c",
            b"\x1b[6;37;17t",
        ];
        for seed in seed..seed + 20_000_u64 {
            let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
            let mut any = |below: usize| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                usize::try_from(state >> 33).unwrap() % below
            };
            let (mut ms, mut units) = (0, Vec::<(u64, Option<u8>)>::new());
            let mut rest: Vec<&[u8]> = Vec::new();
            for _ in 0..=any(12) {
                ms += [0, 0, 10, 40, 90, 150, 400, 2200][any(8)];
                match any(9) {
                    0..=2 => units.push((ms, None)),
                    3 | 4 => units.push((ms, Some(ESC))),
                    5 => units.push((ms, Some(b"x1[]_\\"[any(6)]))),
                    6 if !rest.is_empty() => {
                        let end = rest.remove(any(rest.len()));
                        units.extend(end.iter().map(|byte| (ms, Some(*byte))));
                    }
                    _ => {
                        let answer = answers[any(answers.len())];
                        let (start, end) = answer.split_at(1 + any(answer.len() - 1));
                        units.extend(start.iter().map(|byte| (ms, Some(*byte))));
                        rest.push(end);
                    }
                }
            }
            let start = Instant::now();
            let at = |ms| start + Duration::from_millis(ms);
            let mut replies = Replies::default();
            replies.asked(at(ASKED));
            replies.asked_cell(at(ASKED));
            let what = || format!("CELLIX_SEED={seed}: {units:?}");
            let (mut last, mut byte, mut clicks) = (None, 0, 0);
            let mut check = |given: Vec<usize>, now: u64, byte: u64| {
                for unit in given {
                    assert!(
                        last < Some(unit),
                        "{unit} overtaken by {last:?}, {}",
                        what()
                    );
                    last = Some(unit);
                    let (came, bytes) = units[unit];
                    let from = if bytes.is_some() { byte } else { came };
                    clicks += usize::from(bytes.is_none());
                    let most = ASKED.max(from + 100);
                    assert!(now <= most, "{unit} at {now}, {}", what());
                }
            };
            // As the loop has it: it's woken as something's time is up with nothing there.
            let wakes = |replies: &Replies<usize>, now: u64| {
                let held = replies
                    .undecided()
                    .then(|| at(now) + replies.held_yet(at(now)));
                let end = replies.ends_by().into_iter().chain(held).min()?;
                Some(u64::try_from((end - start).as_millis()).unwrap().max(now))
            };
            let (mut now, mut woken) = (0, 0);
            for (unit, (ms, bytes)) in units.iter().enumerate() {
                while let Some(end) = wakes(&replies, now).filter(|end| end < ms) {
                    woken += 1;
                    assert!(woken < 10_000, "wakes for ever, {}", what());
                    now = end;
                    check(replies.settle(at(now)), now, byte);
                    check(replies.quiet(at(now)), now, byte);
                }
                now = *ms;
                if bytes.is_some() {
                    byte = now;
                }
                let bytes = bytes.map(|byte| [byte]);
                let bytes = bytes.as_ref().map(|byte| &byte[..]);
                check(
                    replies.take(unit, bytes, Marks::default(), at(now)),
                    now,
                    byte,
                );
                if units.get(unit + 1).is_none_or(|(next, _)| *next > now) {
                    check(replies.settle(at(now)), now, byte);
                }
            }
            while let Some(end) = wakes(&replies, now) {
                woken += 1;
                assert!(woken < 10_000, "wakes for ever, {}", what());
                now = end;
                check(replies.settle(at(now)), now, byte);
                check(replies.quiet(at(now)), now, byte);
            }
            assert!(!replies.holding(), "{}", what());
            let all = units.iter().filter(|(_, bytes)| bytes.is_none()).count();
            assert_eq!(clicks, all, "{}", what());
        }
    }

    /// A start of which a wait read the first byte alone: what comes next is held as it would be
    /// for any other, so no click goes past it, and it's given in its time.
    #[test]
    fn what_a_wait_began_is_undecided_as_any_start() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut replies = Replies::default();
        replies.owe(Owed::after(b"\x1b", now));
        let plain = Marks::default;
        assert!(replies.take(b']', Some(b"]"), plain(), at(10)).is_empty());
        assert!(replies.take(b'm', None, plain(), at(20)).is_empty());
        assert!(replies.quiet(at(100)).is_empty());
        // Its time up, it's the answer's that the wait read the start of: the click alone goes on.
        assert_eq!(replies.quiet(at(110)), b"m");
        assert!(!replies.holding());
        for byte in b"11;rgb:1/1/1" {
            let one = [*byte];
            assert!(replies.take(*byte, Some(&one), plain(), at(700)).is_empty());
        }
        assert_eq!(replies.take(b'x', Some(b"x"), plain(), at(710)), b"x");
        // What can't be an answer comes in order.
        let mut replies = Replies::default();
        replies.owe(Owed::after(b"", now));
        for (unit, bytes) in [(b']', Some(&b"]"[..])), (b'm', None)] {
            assert!(replies.take(unit, bytes, plain(), at(10)).is_empty());
        }
        assert_eq!(replies.take(b'x', Some(b"x"), plain(), at(20)), b"]mx");
        // The answer is given up while a click waits: that isn't lost with it.
        let mut replies = Replies::default();
        replies.owe(Owed::after(b"", now));
        for (unit, bytes) in [(b']', Some(&b"]"[..])), (b'm', None)] {
            assert!(replies.take(unit, bytes, plain(), at(1950)).is_empty());
        }
        assert_eq!(replies.settle(at(2000)), b"m");
        assert!(!replies.holding() && replies.ends_by().is_none());
    }

    /// A wait that ended inside an answer which stood inside another hands both on: wherever in
    /// either that was, nothing of them is typed, no Esc comes of the outer one's late end, and
    /// a click goes at once.
    #[test]
    fn answers_a_wait_read_one_inside_another_are_both_dropped() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let outer: [&[u8]; 3] = [
            b"\x1b]11;rgb:1010/1111/1414\x1b\\",
            b"\x1b]11;rgb:10/11/14\x07",
            b"\x1b_Gi=31;OK\x1b\\",
        ];
        for outer in outer {
            for inner in ANSWERS.iter().filter(|inner| inner[1] != outer[1]) {
                for (from, cut) in
                    (5..outer.len()).flat_map(|from| (1..=inner.len()).map(move |cut| (from, cut)))
                {
                    let waited = [&outer[..from], &inner[..cut]].concat();
                    let rest = [&inner[cut..], &outer[from..]].concat();
                    let (rest, last) = rest.split_at(rest.len() - 1);
                    let mut replies = Replies::default();
                    replies.owe(Owed::after(&waited, now));
                    let mut out = Vec::new();
                    for (ms, bytes) in [(10, rest), (700, last), (1500, b"y")] {
                        for byte in bytes {
                            let one = [*byte];
                            let marks = Marks::default();
                            out.extend(replies.take(*byte, Some(&one), marks, at(ms)));
                        }
                        out.extend(replies.take(b'<', None, Marks::default(), at(ms)));
                        out.extend(replies.quiet(at(ms + 300)));
                    }
                    let what = String::from_utf8_lossy(&waited);
                    // An error inside a colour has no end to be told by, but it isn't cut there.
                    assert_eq!(out, b"<<y<", "{what:?} read by a wait");
                    // It answers none of the loop's questions.
                    assert_eq!(replies.take_answer(), None, "{what:?} read by a wait");
                }
            }
        }
        // Of one that the loop read from its ESC on it's told, wherever the outer one began.
        for (waited, read, answer) in [
            (
                &b"\x1b]11;rgb:10/11/14"[..],
                &b"\x1b[6;20;10t"[..],
                Answer::CellSize(10, 20),
            ),
            (b"\x1b]11;rgb:10/", b"\x1b[?62c", Answer::DeviceAttributes),
            (
                b"",
                b"\x1b]11;rgb:10/11/14\x1b[6;20;10t",
                Answer::CellSize(10, 20),
            ),
        ] {
            let mut replies = Replies::default();
            // `filtered` goes by the real clock.
            replies.owe(Owed::after(waited, Instant::now()));
            assert_eq!(filtered(&mut replies, &[read]), b"");
            assert_eq!(replies.take_answer(), Some(answer));
        }
        // What seemed to start inside a whole one wasn't an answer: its ESC was that one's end's,
        // and the next is a key.
        let mut replies = Replies::default();
        replies.owe(Owed::after(b"\x1b]11;rgb:10/11/14\x1b_", now));
        let mut out = replies.take(b'q', Some(b"q"), Marks::default(), at(10));
        out.extend(replies.take(ESC, Some(&[ESC]), Marks::default(), at(500)));
        out.extend(replies.quiet(at(600)));
        assert_eq!(out, b"q\x1b");
    }

    /// One end uses up one ESC. Another that starts an answer inside isn't that one, unless
    /// nothing comes of it.
    #[test]
    fn an_end_uses_up_one_esc() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let whole = b"\x1b]11;rgb:10/11/14\x1b";
        let heard = |inside: &[u8], later: &[(u64, &[u8])]| {
            let mut replies = Replies::default();
            let mut out = Vec::new();
            let first = [&whole[..], inside].concat();
            for (ms, bytes) in [(0, &first[..])].iter().chain(later) {
                for byte in *bytes {
                    let one = [*byte];
                    out.extend(replies.take(*byte, Some(&one), Marks::default(), at(*ms)));
                }
                out.extend(replies.quiet(at(ms + 150)));
            }
            out
        };
        // The other answer had it: the colour's own is still to come.
        let own: [(u64, &[u8]); 3] = [(500, b"\x1b"), (900, b"\\"), (1200, b"x")];
        assert_eq!(heard(b"_Gi=31;OK\x1b\\", &own), b"x");
        // No answer came of it, or a key came behind it: the next is a key.
        let press: [(u64, &[u8]); 2] = [(500, b"\x1b"), (900, b"y")];
        assert_eq!(heard(b"[q", &press), b"[q\x1by");
        assert_eq!(heard(b"x", &press), b"x\x1by");
        // Its `\` is dropped behind a key as well, and the next one is typed.
        assert_eq!(heard(b"x", &[(500, b"\\"), (900, b"\\")]), b"x\\");
    }

    /// An answer cut anywhere past its start, with presses of Esc, clicks and letters between its
    /// pieces, at random: no Esc is given that wasn't pressed, counted at every step, nothing of
    /// the answer is typed, and it's whole. Letters are only typed where they're no part of it.
    #[test]
    fn no_esc_is_given_that_wasnt_pressed() {
        let seed = std::env::var("CELLIX_SEED").map_or(1, |seed| seed.parse().unwrap());
        let answers: [&[u8]; 3] = [
            b"\x1b]11;rgb:1010/1111/1414\x1b\\",
            b"\x1b]11;rgb:10/11/14\x07",
            b"\x1b_Gi=31;OK\x1b\\",
        ];
        let mut presses = [(0, 0); 2];
        for seed in seed..seed + 20_000_u64 {
            let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
            let mut any = |below: usize| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                usize::try_from(state >> 33).unwrap() % below
            };
            let answer = answers[any(3)];
            let all = answer.len();
            let body = all - if answer.ends_with(b"\\") { 2 } else { 1 };
            // Its end may never come.
            let lost = any(10) < 3;
            let mut cuts: Vec<usize> = (0..=any(3))
                .map(|_| [all - 1, body, 5 + any(all - 5)][any(3)])
                .collect();
            cuts.push(all);
            if lost {
                cuts = vec![body];
            }
            cuts.sort_unstable();
            cuts.dedup();
            // The answer's own, or the person's.
            let mut units: Vec<(u64, Option<u8>, bool)> = Vec::new();
            let (mut ms, mut from) = ([0, 30, 200, 300][any(4)], 0);
            // The first piece may have been read by a wait, before the loop.
            let waited: &[u8] = if any(2) == 0 { &answer[..cuts[0]] } else { b"" };
            if !waited.is_empty() {
                ms = 0;
            }
            let last = ms + 1900;
            for cut in cuts {
                if from > 0 || waited.is_empty() {
                    units.extend(
                        answer[from..cut]
                            .iter()
                            .map(|byte| (ms, Some(*byte), false)),
                    );
                }
                from = cut;
                // Behind its end's ESC a letter is one, though a `\` is still to come.
                let mut ended = cut == body + 1 && cut < all;
                for _ in 0..any(if lost { 9 } else { 4 }) {
                    ms = last.min(ms + [0, 10, 40, 90, 150, 300][any(6)]);
                    let press = match any(4) {
                        0 | 1 => Some(ESC),
                        2 if ended => Some(b'x'),
                        _ => None,
                    };
                    ended |= press == Some(ESC) && cut == body;
                    units.push((ms, press, true));
                }
                ms = last.min(ms + [0, 60, 300][any(3)]);
            }
            let start = Instant::now();
            let at = |ms| start + Duration::from_millis(ms);
            let mut replies = Replies::default();
            replies.asked(at(250));
            if !waited.is_empty() {
                replies.owe(Owed::after(waited, start));
            }
            let what = || format!("CELLIX_SEED={seed}: {waited:?}, then {units:?}");
            let (mut pressed, mut given, mut others) = (0, 0, Vec::new());
            let mut check = |units_given: Vec<usize>, pressed: usize| {
                for unit in units_given {
                    let (_, byte, _) = units[unit];
                    if byte == Some(ESC) {
                        given += 1;
                        assert!(given <= pressed, "nobody pressed it, {}", what());
                    } else {
                        others.push(unit);
                    }
                }
            };
            let wakes = |replies: &Replies<usize>, now: u64| {
                let held = replies
                    .undecided()
                    .then(|| at(now) + replies.held_yet(at(now)));
                let end = replies.ends_by().into_iter().chain(held).min()?;
                Some(u64::try_from((end - start).as_millis()).unwrap().max(now))
            };
            let (mut now, mut woken) = (0, 0);
            for (unit, (ms, byte, by_hand)) in units.iter().enumerate() {
                while let Some(end) = wakes(&replies, now).filter(|end| end < ms) {
                    woken += 1;
                    assert!(woken < 10_000, "wakes for ever, {}", what());
                    now = end;
                    check(replies.settle(at(now)), pressed);
                    check(replies.quiet(at(now)), pressed);
                }
                now = *ms;
                pressed += usize::from(*by_hand && *byte == Some(ESC));
                let byte = byte.map(|byte| [byte]);
                let bytes = byte.as_ref().map(|byte| &byte[..]);
                check(
                    replies.take(unit, bytes, Marks::default(), at(now)),
                    pressed,
                );
            }
            while let Some(end) = wakes(&replies, now) {
                woken += 1;
                assert!(woken < 10_000, "wakes for ever, {}", what());
                now = end;
                check(replies.settle(at(now)), pressed);
                check(replies.quiet(at(now)), pressed);
            }
            let typed =
                |(_, byte, by_hand): &(u64, Option<u8>, bool)| *by_hand && *byte != Some(ESC);
            let wanted: Vec<usize> = (0..units.len()).filter(|n| typed(&units[*n])).collect();
            assert_eq!(others, wanted, "{}", what());
            let colour = answer
                .strip_prefix(b"\x1b]11;")
                .map(|_| answer[5..body].to_vec());
            // One that began in a wait is that wait's, which gave up on it.
            let colour = colour.filter(|_| waited.is_empty());
            if !lost {
                assert_eq!(replies.take_background(), colour, "{}", what());
            }
            assert!(given + 1 >= pressed, "one end used up two, {}", what());
            let apart = &mut presses[usize::from(lost || !waited.is_empty())];
            *apart = (apart.0 + pressed, apart.1 + given);
        }
        // One pressed right behind a whole body is taken for its end's, unless that comes at once.
        // Where the end never comes there are more presses behind it, and one of them in each may
        // be taken for it: those, and what began in a wait, are counted by themselves.
        let [whole, others] = presses;
        assert!(whole.1 * 100 > whole.0 * 90, "{whole:?}");
        assert!(others.1 * 100 > others.0 * 75, "{others:?}");
    }

    /// Which bodies say all, and so end with the ESC behind them. No part of a colour does.
    #[test]
    fn a_body_that_says_all_is_known() {
        for whole in [
            "rgb:1010/1111/1414",
            "rgb:10/11/14",
            "rgb:1/F/a",
            "rgba:00/00/00/ff",
            "#101114",
            "#101011111414",
        ] {
            assert!(says_all(true, whole.as_bytes()), "{whole}");
        }
        for whole in ["rgb:1010/1111/1414", "rgb:10/11/14", "rgba:00/00/00/ff"] {
            for cut in 0..whole.len() {
                assert!(
                    !says_all(true, &whole.as_bytes()[..cut]),
                    "{whole} to {cut}"
                );
            }
        }
        for none in [
            "rgb:1010/1111/14141",
            "rgb:10/11/14/18",
            "rgb://",
            "rgb:1x/11/14",
            "11",
        ] {
            assert!(!says_all(true, none.as_bytes()), "{none}");
        }
        assert!(says_all(false, b"31;OK"));
        for none in ["31;O", "31;ENOENT:OK", "31;ENOENT", "OK", "31;"] {
            assert!(!says_all(false, none.as_bytes()), "{none}");
        }
    }

    /// While a cell's answer is to come an ESC alone is held for it, as for the colour's, and no
    /// longer once that has come.
    #[test]
    fn an_esc_is_held_for_the_cells_answer() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        let mut replies = Replies::default();
        replies.asked_cell(now + ms(250));
        assert_eq!(replies.held_for(now), Duration::ZERO, "nothing is held");
        assert!(taken(&mut replies, ESC).is_empty());
        assert_eq!(replies.held_for(now + ms(50)), ms(200));
        assert!(replies.waiting(now + ms(400)));
        assert!(!replies.waiting(now + ms(251) + LATE));
        replies.asked(now + ms(300));
        assert_eq!(replies.held_for(now + ms(50)), ms(250), "for the later");
        replies.cell_heard();
        assert_eq!(replies.held_for(now + ms(50)), ms(250));
        replies.asked = None;
        assert_eq!(replies.held_for(now + ms(50)), Duration::ZERO);
        assert!(!replies.waiting(now + ms(50)));
    }

    #[test]
    fn every_answer_is_dropped_and_the_keys_round_it_kept() {
        for answer in ANSWERS {
            let stream = [b"ab".as_slice(), answer, b"cd"].concat();
            assert_eq!(
                whole(&[&stream]),
                b"abcd",
                "{:?}",
                String::from_utf8_lossy(answer)
            );
        }
        // All of them at once, as a slow terminal sends the lot.
        let all = ANSWERS.concat();
        assert_eq!(whole(&[&all, b"x"]), b"x");
    }

    /// An answer can come in pieces, a read each, split anywhere: it's dropped all the same.
    #[test]
    fn an_answer_in_pieces_across_reads_is_dropped() {
        for answer in ANSWERS {
            let stream = [answer, b"x"].concat();
            for cut in 1..stream.len() {
                let (first, second) = stream.split_at(cut);
                assert_eq!(
                    whole(&[first, second]),
                    b"x",
                    "{:?} cut at {cut}",
                    String::from_utf8_lossy(answer)
                );
            }
            // A byte a read.
            let bytes: Vec<&[u8]> = stream.chunks(1).collect();
            assert_eq!(whole(&bytes), b"x", "{:?}", String::from_utf8_lossy(answer));
        }
    }

    /// A wait that ran out partway through an answer says how far it read, and the rest that
    /// comes later is dropped: from every point in every answer.
    #[test]
    fn the_rest_of_an_answer_a_wait_began_is_dropped() {
        // As long as they may be, too, with what isn't a number past that (codex-review on
        // 1041eac99).
        let long = ["c", "$y"].map(|end| format!("\x1b[?{}{end}", "1".repeat(48)).into_bytes());
        let answers = ANSWERS.iter().map(|answer| answer.to_vec());
        for answer in answers.chain(long) {
            for cut in 1..answer.len() {
                let (started, rest) = answer.split_at(cut);
                let mut read = Read::default();
                read.feed(started);
                let mut replies = Replies::default();
                replies.owe(Owed {
                    seeds: read.seeds(),
                    until: Instant::now() + LATE,
                });
                let mut out = filtered(&mut replies, &[rest, b"x"]);
                out.extend(replies.release());
                assert_eq!(
                    out,
                    b"x",
                    "{:?} read up to {cut}",
                    String::from_utf8_lossy(&answer)
                );
            }
        }
        // Read apart, too: its last byte comes after all that's held had its time. No Esc comes
        // of its end's, but where nobody can say whether an error's words were all there.
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        for answer in ANSWERS {
            for cut in 1..answer.len() - 1 {
                let mut replies = Replies::default();
                replies.owe(Owed::after(&answer[..cut], now));
                let (rest, last) = answer[cut..].split_at(answer.len() - cut - 1);
                let mut out = Vec::new();
                let mut take = |ms: u64, bytes: &[u8]| {
                    for byte in bytes {
                        let one = [*byte];
                        out.extend(replies.take(*byte, Some(&one), Marks::default(), at(ms)));
                    }
                    out.extend(replies.quiet(at(ms + 300)));
                };
                take(10, rest);
                take(700, last);
                take(1100, b"x");
                let error = answer.windows(6).any(|part| part == b"EINVAL");
                let given: &[u8] = if error { b"\x1bx" } else { b"x" };
                let what = String::from_utf8_lossy(answer);
                assert_eq!(out, given, "{what:?} read up to {cut}");
            }
        }
        // A wait that ended between answers leaves nothing to drop.
        let mut read = Read::default();
        read.feed(b"\x1b[?62c");
        assert!(read.seeds().is_empty());
    }

    /// What a person types is never an answer: Alt+] or Esc alone, text with `rgb:` in it,
    /// and keys that start as an answer would and then don't go on as one.
    #[test]
    fn typing_that_looks_like_an_answer_still_arrives() {
        for typed in [
            b"\x1b]".as_slice(),
            b"\x1b",
            b"\x1b_",
            b"11;rgb:1010/1111/1414",
            b"colour = rgb:ff/ff/ff;",
            b"\x1b]5522;type=read\x1b\\",
            b"\x1b]1x",
            b"\x1b_Gx",
            b"\x1b[?62;22x",
            b"\x1b[6;37;17A",
            b"\x1b[?1016$c",
            b"\x1b[?;1c",
            b"\x1b[?;1u",
            b"\x1b[?;1$y",
            b"\x1b[?c",
            b"\x1b[?997;3n",
            b"\x1b[?997;12n",
            b"\x1b[?1997;1n",
            b"\x1b[?99;71n",
            b"\x1b[997;1n",
            b"\x1bx\x1b\x1b]q",
            b"\x1b\\",
        ] {
            let apart: Vec<_> = typed.chunks(1).collect();
            for sent in [vec![typed], apart] {
                assert_eq!(whole(&sent), typed, "{:?}", String::from_utf8_lossy(typed));
            }
        }
        // As many numbers as the crossterm fork takes for an answer's, and one more.
        let long = |count| [b"\x1b[?".as_slice(), &vec![b'1'; count], b"c"].concat();
        assert_eq!(whole(&[&long(48)]), b"");
        assert_eq!(whole(&[&long(49)]), long(49));
        // Held while it may be an answer's start, and given back once no more comes.
        let mut replies = Replies::default();
        assert!(filtered(&mut replies, &[b"\x1b]1"]).is_empty());
        assert_eq!(replies.release(), b"\x1b]1");
        // An answer right after a key that looked like one's start: the key, then nothing.
        assert_eq!(whole(&[b"\x1b\x1b]11;rgb:1/1/1\x07"]), b"\x1b");
    }

    /// That the system went dark or light, which a program before Cellix may have asked to be told
    /// and left on, is no typing where it comes as keys, whole or a byte at a time.
    #[test]
    fn the_word_that_the_system_went_dark_is_not_typed() {
        for said in [b"\x1b[?997;1n", b"\x1b[?997;2n"] {
            assert_eq!(whole(&[said, b"x"]), b"x");
            let apart: Vec<_> = said.chunks(1).collect();
            assert_eq!(whole(&apart), b"");
        }
    }

    /// Held starts wait a moment for their rest only while answers are owed.
    #[test]
    fn a_held_start_waits_only_while_answers_are_owed() {
        let now = Instant::now();
        let mut replies = Replies::default();
        assert!(filtered(&mut replies, &[b"\x1b"]).is_empty());
        assert!(!replies.waiting(now), "nothing owed");
        replies.owe(Owed {
            seeds: Vec::new(),
            until: now + LATE,
        });
        assert!(replies.waiting(now));
        assert!(!replies.waiting(now + LATE));
        assert_eq!(replies.release(), b"\x1b");
        assert!(!replies.waiting(now), "nothing held");
    }

    /// The colour a late answer says is kept for the loop, the latest whole one.
    #[test]
    fn a_late_background_answer_says_its_colour() {
        let mut replies = Replies::default();
        let out = filtered(
            &mut replies,
            &[b"\x1b]11;rgb:1010/1111/1414\x1b\\a\x1b]11;rgb:eeee/eeee/eeee\x07"],
        );
        assert_eq!(out, b"a");
        assert_eq!(
            replies.take_background().as_deref(),
            Some(b"rgb:eeee/eeee/eeee".as_slice())
        );
        assert_eq!(replies.take_background(), None);
        // One cut short says nothing.
        filtered(&mut replies, &[b"\x1b]11;rgb:1010"]);
        assert_eq!(replies.take_background(), None);
    }
}
