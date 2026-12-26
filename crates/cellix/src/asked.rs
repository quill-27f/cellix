//! What the running window has asked the terminal and not heard yet: its background's colour, as
//! the window comes back to the front, and how big a cell is, once the window has changed.
//!
//! The question is written and nothing waits for it: the answer comes to the loop with the keys,
//! told from them by `cellix_term::Replies`. A wait of its own read whatever came in that time as
//! well, up to a second under tmux, and lost it: keys, a press, the end of a paste, the word that
//! the window had gone behind another (to-do #314).
//!
//! Of the colour's one is out at a time: wanted again meanwhile, it's asked once that one is
//! answered or has had its time. Neither kind waits for the other. The colour's asks for no device
//! attributes behind it: those close the question for a cell's size, and must be of no other.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::time::{Duration, Instant};

use cellix_term::Multiplexer;

/// How long an answer is waited for before Cellix goes on without it.
pub const ANSWER: Duration = Duration::from_millis(250);
/// The same through tmux, a round trip further.
const ANSWER_THROUGH: Duration = Duration::from_millis(750);

fn answer() -> Duration {
    cellix_term::waits(ANSWER)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Question {
    /// The terminal behind tmux is telling tmux its colour. That answer tmux keeps, so a cell's
    /// size is asked right after it, and its coming is the word that tmux has heard.
    Refresh,
    /// The colour, of whoever answers: the terminal, or tmux for itself.
    Colour,
}

/// The colour's question, for a terminal behind tmux, asked through it or not, or behind none.
pub struct AskedColour {
    /// Through tmux, whose own answer is current only once the terminal has told it.
    through: bool,
    /// What's out, and until when what follows waits for it.
    out: Option<(Question, Instant)>,
    /// What's to be asked, once nothing is out and the input isn't inside anything.
    next: Option<Question>,
}

impl AskedColour {
    pub fn new(multiplexer: Multiplexer, passthrough: bool) -> Self {
        Self {
            through: multiplexer == Multiplexer::Tmux && passthrough,
            out: None,
            next: None,
        }
    }

    /// The colour is wanted. A Windows console isn't asked: it answers no one.
    pub fn want(&mut self) {
        self.next = cfg!(unix).then_some(if self.through {
            Question::Refresh
        } else {
            Question::Colour
        });
    }

    /// Someone said a background's colour.
    pub fn colour_came(&mut self) {
        if matches!(self.out, Some((Question::Colour, _))) {
            self.out = None;
        }
    }

    /// The terminal said a cell's size. Where that says tmux has heard its colour, tmux is asked.
    pub fn size_came(&mut self) {
        if matches!(self.out, Some((Question::Refresh, _))) {
            self.told();
        }
    }

    /// Tmux knows the colour, or won't in time. Wanted again since, the terminal goes first.
    fn told(&mut self) {
        self.out = None;
        self.next = self.next.or(Some(Question::Colour));
    }

    /// Asks what's due by `now`, only where the input is `clear`, inside no paste and no message:
    /// the answer would come in the midst of it, and be taken into a paste as its text. Says
    /// whether it asked the colour itself, whose answer may come from now on.
    pub fn due(&mut self, out: &mut impl Write, now: Instant, clear: bool) -> io::Result<bool> {
        match self.out {
            Some((_, until)) if now < until => return Ok(false),
            Some((Question::Refresh, _)) => self.told(),
            _ => self.out = None,
        }
        if !clear {
            return Ok(false);
        }
        let Some(question) = self.next.take() else {
            return Ok(false);
        };
        let (asks, wait) = match question {
            Question::Refresh => (
                cellix_term::REFRESH_TMUX_COLOUR,
                cellix_term::waits(ANSWER_THROUGH),
            ),
            Question::Colour => (cellix_term::ASK_COLOUR, answer()),
        };
        write!(out, "{asks}")?;
        out.flush()?;
        self.out = Some((question, now + wait));
        Ok(question == Question::Colour)
    }

    /// Until when an answer is waited for, if one is.
    pub fn until(&self, now: Instant) -> Option<Instant> {
        self.out
            .map(|(_, until)| until)
            .filter(|&until| now < until)
    }

    /// The same though that has passed, as long as `due` hasn't seen it.
    pub fn out(&self) -> Option<Instant> {
        self.out.map(|(_, until)| until)
    }

    /// When `due` next has something to do though nothing comes in.
    pub fn wake(&self) -> Option<Instant> {
        let (question, until) = self.out?;
        (question == Question::Refresh || self.next.is_some()).then_some(until)
    }
}

/// How long at the most a question for the cell's size is out in a terminal that closes its
/// answers. The first that isn't closed by then is the last that was to be.
const GIVE_UP: Duration = Duration::from_secs(1);

/// What came of the cell's question, for the loop to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellStep {
    /// It was asked just now.
    pub asked: bool,
    /// Nothing is known better than what the window's pixels over its cells come to: a guess, to
    /// lay out by.
    pub guess: bool,
    /// The cells are known as well as they'll be: a frame painted from here can be pressed.
    pub settles: bool,
}

/// A question for the cell's size that's out.
struct CellQuestion {
    asked: Instant,
    /// When a size came for it.
    sized: Option<Instant>,
    /// The device attributes were asked behind it.
    closed: bool,
    /// Its time for an answer has been seen to pass.
    waited: bool,
}

impl CellQuestion {
    /// Until when it's waited for the attributes that close it: from its size on, those have as
    /// long as an answer has.
    fn closes_by(&self) -> Instant {
        let last = self.asked + cellix_term::waits(GIVE_UP);
        self.sized.map_or(last, |at| last.min(at + answer()))
    }
}

/// The questions for a cell's size. A window that has changed is settled only by the answer to a
/// question asked since its last change. Which one a size answers it doesn't say. A terminal that
/// said its size and then its device attributes as Cellix started is asked for both each time:
/// it answers in the order it's asked, so each such pair closes the question that has been out
/// longest. So there each change is asked about as it's due, however many are out, and none waits
/// for another's answer. Till the last is closed the guess is drawn, the keys and the wheel go
/// on, and only a press waits.
///
/// The first pair that doesn't come in its time and its order ends that for the window's life,
/// here and nowhere else (`unfence`). From then on one question is out at a time and has its
/// whole quarter of a second, since what was given up may come in it, and the last size counts. If
/// the last question then goes without a size, that's asked once more, so a lost answer costs a
/// press a second and a quarter at the most, once in a window. A
/// terminal that never closed its answers has the same time, and settles by the size. One that
/// never said its size isn't asked.
pub struct AskedCell {
    /// The terminal says its cell's size.
    asks: bool,
    /// And its device attributes behind it, which close the question.
    closes: bool,
    /// An answer was given up, and may come in another's time.
    late: bool,
    /// That has just ended, and the size is to be asked once more should the last question go
    /// without one.
    again: bool,
    /// What's due is that once more.
    once_more: bool,
    /// A size has come since the last change was asked about, whichever question it's told to be
    /// for. It's kept apart from those: with an answer lost they're one behind, and a guess is no
    /// better than what the terminal did say.
    measured: bool,
    /// When it's to be asked, the window having changed.
    pub due: Option<Instant>,
    /// What's out, the oldest first.
    out: VecDeque<CellQuestion>,
    /// Something that was asked hasn't come.
    owes: bool,
}

impl AskedCell {
    pub fn new(asks: bool, closes: bool) -> Self {
        Self {
            asks,
            closes: asks && closes,
            late: false,
            again: false,
            once_more: false,
            measured: false,
            due: None,
            out: VecDeque::new(),
            owes: false,
        }
    }

    /// The window changed, and is asked about at `due` unless it changes again. An answer to what
    /// is out settles nothing now.
    pub fn changed(&mut self, due: Instant) {
        self.due = Some(due);
        self.once_more = false;
    }

    /// Asks what's due by `now`, in a `clear` input, and looks how long what's out has been.
    pub fn due(&mut self, out: &mut impl Write, now: Instant, clear: bool) -> io::Result<CellStep> {
        let mut step = CellStep::default();
        if let Some(last) = self.out.back_mut()
            && now >= last.asked + answer()
            && !last.waited
        {
            last.waited = true;
            step.guess = !self.measured;
        }
        if self.closes && self.out.front().is_some_and(|q| now >= q.closes_by()) {
            self.unfence();
        }
        if !self.closes && self.out.front().is_some_and(|q| now >= q.asked + answer()) {
            let question = self.out.pop_front().expect("just seen");
            self.late |= question.sized.is_none();
            self.owes = question.sized.is_none() || question.closed;
            let again = std::mem::take(&mut self.again) && question.sized.is_none();
            if self.due.is_none() && again {
                // An answer was lost, and nobody can say whose the last size was. No press goes
                // by a guess that the terminal can still put right.
                self.due = Some(now);
                self.once_more = true;
            } else if self.due.is_none() {
                step.settles = true;
                step.guess |= !self.measured;
            }
        }
        if self.due.is_none_or(|at| now < at) {
            return Ok(step);
        }
        if !self.asks {
            self.due = None;
            step.guess = true;
            step.settles = true;
        } else if clear && self.may_ask() {
            let asks = if self.closes {
                cellix_term::ASK_CELL_CLOSED
            } else {
                cellix_term::ASK_CELL
            };
            write!(out, "{asks}")?;
            out.flush()?;
            self.due = None;
            self.owes = true;
            self.measured &= std::mem::take(&mut self.once_more);
            self.out.push_back(CellQuestion {
                asked: now,
                sized: None,
                closed: self.closes,
                waited: false,
            });
            step.asked = true;
        }
        Ok(step)
    }

    /// Whether another may go out: where nothing tells their answers apart, one at a time.
    fn may_ask(&self) -> bool {
        self.closes || self.out.is_empty()
    }

    /// This terminal's pairs are no longer gone by. Only the last question can still settle the
    /// window.
    fn unfence(&mut self) {
        self.closes = false;
        self.late = true;
        self.again = true;
        let last = self.out.pop_back();
        self.out.clear();
        self.out.extend(last);
    }

    /// The terminal said a cell's size, by `now`. Whether that settles the window.
    pub fn size_came(&mut self, now: Instant) -> bool {
        self.measured = true;
        let Some(question) = self.out.front_mut() else {
            return false;
        };
        if self.closes && question.sized.is_some() {
            // Two with nothing between them that closed the first: the order is lost. It may be
            // the last question's, or not.
            self.unfence();
            return false;
        }
        question.sized.get_or_insert(now);
        if self.closes || self.late {
            return false;
        }
        self.out.clear();
        self.owes = false;
        self.due.is_none()
    }

    /// The terminal said its device attributes. Whether that settles the window. With no size
    /// before them it answers in another order than it did, and is no longer gone by.
    pub fn closed(&mut self) -> bool {
        let Some(question) = self.out.front().filter(|_| self.closes) else {
            return false;
        };
        if question.sized.is_none() {
            self.unfence();
            return false;
        }
        self.out.pop_front();
        self.owes = !self.out.is_empty();
        !self.owes && self.due.is_none()
    }

    /// Whether anything that was asked may still come.
    pub fn owes(&self) -> bool {
        self.owes
    }

    /// When `due` next has something to do though nothing comes in.
    pub fn wake(&self, clear: bool) -> Option<Instant> {
        let ends = self.out.front().map(|question| {
            if self.closes {
                question.closes_by()
            } else {
                question.asked + answer()
            }
        });
        let guess = self.out.back().filter(|question| !question.waited);
        let asks = !self.asks || clear && self.may_ask();
        let due = self.due.filter(|_| asks);
        let guess = guess.map(|question| question.asked + answer());
        ends.into_iter().chain(guess).chain(due).min()
    }

    /// Until when a Cellix that leaves waits for what's out.
    pub fn out(&self) -> Option<Instant> {
        self.out.back().map(|question| question.asked + answer())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const REFRESH: &str = cellix_term::REFRESH_TMUX_COLOUR;
    const COLOUR: &str = cellix_term::ASK_COLOUR;

    struct Asking {
        asked: AskedColour,
        from: Instant,
    }

    impl Asking {
        fn new(multiplexer: Multiplexer, passthrough: bool) -> Self {
            Self {
                asked: AskedColour::new(multiplexer, passthrough),
                from: Instant::now(),
            }
        }

        /// What's written so many milliseconds in.
        fn at(&mut self, ms: u64, clear: bool) -> String {
            let mut out = Vec::new();
            let now = self.from + Duration::from_millis(ms);
            let asked = self.asked.due(&mut out, now, clear).unwrap();
            let out = String::from_utf8(out).unwrap();
            assert_eq!(asked, out == COLOUR);
            out
        }
    }

    struct Cells {
        cell: AskedCell,
        from: Instant,
    }

    impl Cells {
        fn new(asks: bool, closes: bool) -> Self {
            Self {
                cell: AskedCell::new(asks, closes),
                from: Instant::now(),
            }
        }

        /// The window changes so many milliseconds in, to be asked about 200 later.
        fn changes(&mut self, ms: u64) {
            self.cell
                .changed(self.from + Duration::from_millis(ms + 200));
        }

        /// What's to be done so many milliseconds in: a(sked), g(uess), s(ettled).
        fn at(&mut self, ms: u64) -> String {
            let mut out = Vec::new();
            let now = self.from + Duration::from_millis(ms);
            let step = self.cell.due(&mut out, now, true).unwrap();
            let written = match (step.asked, self.cell.closes) {
                (false, _) => "",
                (true, true) => cellix_term::ASK_CELL_CLOSED,
                (true, false) => cellix_term::ASK_CELL,
            };
            assert_eq!(String::from_utf8(out).unwrap(), written);
            let said = [(step.asked, 'a'), (step.guess, 'g'), (step.settles, 's')];
            said.iter().filter(|(is, _)| *is).map(|(_, c)| c).collect()
        }

        /// Whether a size settles it, so many milliseconds in.
        fn sized(&mut self, ms: u64) -> bool {
            self.cell.size_came(self.from + Duration::from_millis(ms))
        }
    }

    /// Only what closes the question asked after the last change settles the window, and the guess
    /// meanwhile doesn't.
    #[test]
    fn a_window_is_settled_by_the_answer_closed_since_its_last_change() {
        let mut cells = Cells::new(true, true);
        cells.changes(0);
        assert_eq!(cells.at(199), "");
        assert_eq!(cells.at(200), "a");
        assert_eq!(cells.at(449), "");
        assert_eq!(cells.at(450), "g");
        assert_eq!(cells.at(500), "", "once");
        assert!(!cells.sized(550), "not closed yet");
        assert!(cells.cell.owes());
        assert!(cells.cell.closed());
        assert!(!cells.cell.owes());
        assert!(!cells.cell.closed(), "nothing is out");
        // Said again behind that, it takes nothing back.
        assert!(!cells.sized(551));
        // Changed again with a question out, that one's answer is of the window before.
        cells.changes(1000);
        assert_eq!(cells.at(1200), "a");
        cells.changes(1210);
        assert!(!cells.sized(1220));
        assert!(!cells.cell.closed());
        assert_eq!(cells.at(1410), "a");
        assert!(!cells.sized(1420));
        assert!(cells.cell.closed());
    }

    /// Over a slow link each change is asked about as it's due, and the pairs that come back
    /// close them in turn: nothing is given up, and the last settles the window.
    #[test]
    fn a_change_waits_for_no_answer_to_the_one_before() {
        let mut cells = Cells::new(true, true);
        for ms in [0, 210, 420] {
            cells.changes(ms);
            assert_eq!(cells.at(ms + 200), "a");
        }
        for ms in [550, 760] {
            assert!(!cells.sized(ms));
            assert!(!cells.cell.closed());
            assert_eq!(cells.at(ms), "");
        }
        assert_eq!(cells.at(870), "", "what was said last stands");
        assert!(!cells.sized(970));
        assert!(cells.cell.closed());
        assert!(cells.cell.closes);
    }

    /// What a terminal says to what's written, so many milliseconds behind, but for the one piece
    /// it loses: when the window is settled, and by the size of which change (0 is the guess).
    fn settled_by(changes: &[u64], behind: u64, lost: (usize, &str)) -> (u64, usize) {
        let mut cells = Cells::new(true, true);
        let mut said: VecDeque<(u64, Option<usize>)> = VecDeque::new();
        let (mut change, mut asked, mut size, mut settled) = (0, 0, 0, None);
        for ms in 0..2600 {
            if changes.contains(&ms) {
                cells.changes(ms);
                (change, settled) = (change + 1, None);
            }
            while said.front().is_some_and(|(at, _)| *at == ms) {
                let (_, piece) = said.pop_front().expect("just seen");
                let settles = if let Some(of) = piece {
                    size = of;
                    cells.sized(ms)
                } else {
                    cells.cell.closed()
                };
                if settles {
                    settled = Some((ms, size));
                }
            }
            let step = cells.at(ms);
            if step.contains('g') {
                size = 0;
            }
            if step.contains('s') {
                settled = Some((ms, size));
            }
            if step.contains('a') {
                let is_lost = |piece: &str| lost.0 == asked && lost.1.contains(piece);
                if !is_lost("size") {
                    said.push_back((ms + behind, Some(change)));
                }
                if cells.cell.closes && !is_lost("attributes") {
                    said.push_back((ms + behind, None));
                }
                asked += 1;
            }
        }
        settled.expect("never settled")
    }

    /// Whichever one piece of whichever answer is lost, a size, the attributes or both, the window
    /// is settled by the size said since its last change, never by one before it nor by a guess,
    /// and in a second and a quarter from when that change was due (codex-review on ca13ba8eb, 1).
    #[test]
    fn a_lost_answer_costs_time_and_no_wrong_size() {
        let mut longest = 0;
        for changes in [
            &[0][..],
            &[0, 210],
            &[0, 215],
            &[0, 210, 420],
            &[0, 15, 300],
            &[0, 250, 520, 900],
            &[0, 700],
            &[0, 1100],
        ] {
            for behind in [1, 10, 100, 240] {
                for question in 0..6 {
                    for lost in ["", "size", "attributes", "size and attributes"] {
                        let (at, by) = settled_by(changes, behind, (question, lost));
                        let what = format!("{changes:?}, {behind} ms, {lost:?} of {question}");
                        assert_eq!(by, changes.len(), "{what}");
                        longest = longest.max(at - (changes.last().unwrap() + 200));
                    }
                }
            }
        }
        assert_eq!(longest, 1250);
    }

    /// Codex-review's sequence: only the first's attributes are lost, and the second is answered
    /// in full. That size stands, though the terminal says nothing more.
    #[test]
    fn a_guess_takes_the_place_of_no_size_that_was_said() {
        let mut cells = Cells::new(true, true);
        cells.changes(0);
        assert_eq!(cells.at(200), "a");
        assert!(!cells.sized(210));
        cells.changes(215);
        assert_eq!(cells.at(415), "a");
        assert!(!cells.sized(425));
        assert!(!cells.cell.closed());
        assert_eq!(cells.at(664), "");
        assert_eq!(cells.at(665), "a", "once more");
        assert_eq!(cells.at(914), "");
        assert_eq!(cells.at(915), "s");
    }

    /// Known, and as it is: a whole answer said twice, with a newer question out, closes that one
    /// too. The window is settled by the size before its last change, and a press goes by that till
    /// the newer answer comes, which is laid out whenever it does. No terminal is known to say one
    /// twice. A size or the attributes alone said twice settle nothing.
    #[test]
    fn an_answer_said_twice_closes_the_question_behind_it() {
        let two_out = || {
            let mut cells = Cells::new(true, true);
            for ms in [0, 210] {
                cells.changes(ms);
                assert_eq!(cells.at(ms + 200), "a");
            }
            assert!(!cells.sized(500));
            assert!(!cells.cell.closed());
            cells
        };
        let mut cells = two_out();
        assert!(!cells.sized(501));
        assert!(cells.cell.closed(), "by the size before");
        // Its own comes, with nothing out.
        assert!(!cells.sized(710));
        assert!(!cells.cell.closed());
        assert!(cells.cell.closes);

        let mut cells = two_out();
        assert!(!cells.sized(501), "the size twice");
        assert_eq!(cells.at(660), "");
        assert!(!cells.sized(710));
        assert!(!cells.cell.closed());
        assert!(!cells.cell.closes, "the order is lost");
        assert_eq!(cells.at(711), "s", "by its time, and its own size");

        let mut cells = two_out();
        assert!(!cells.cell.closed(), "the attributes twice");
        assert!(!cells.cell.closes);
        assert_eq!(cells.at(660), "a", "once more");
        assert_eq!(cells.at(910), "s", "by what was said last");
    }

    /// The first that isn't closed in a second ends that for the window. From then on nothing but
    /// its size is asked, and each change is settled in its time: what was given up and comes in
    /// that settles nothing.
    #[test]
    fn an_answer_that_never_came_isnt_taken_for_the_next() {
        let mut cells = Cells::new(true, true);
        cells.changes(0);
        assert_eq!(cells.at(200), "a");
        assert_eq!(cells.at(450), "g");
        assert_eq!(cells.at(1199), "");
        assert_eq!(cells.at(1200), "a", "once more, the size alone");
        assert!(!cells.cell.closes);
        assert!(cells.cell.owes());
        assert_eq!(cells.at(1449), "");
        assert_eq!(cells.at(1450), "gs");
        cells.changes(1500);
        assert_eq!(cells.at(1700), "a");
        assert!(!cells.sized(1710), "the first one's");
        assert!(!cells.cell.closed());
        assert!(!cells.sized(1800), "its own");
        assert_eq!(cells.at(1949), "");
        assert_eq!(cells.at(1950), "s", "a size came: no guess");
        assert!(!cells.cell.owes());
        for ms in [5000, 10_000] {
            cells.changes(ms);
            assert_eq!(cells.at(ms + 200), "a");
            assert_eq!(cells.at(ms + 450), "gs");
        }
    }

    /// The size is asked once more where the answer hasn't come within a second, and only then: to
    /// the millisecond, never twice, and never again in that window, whatever comes of it.
    #[test]
    fn a_size_is_asked_once_more_only_past_a_second() {
        // From the millisecond after the question on.
        for answered in (1..1500).map(Some).chain([None]) {
            let mut cells = Cells::new(true, true);
            let mut asked = Vec::new();
            for ms in 0..12_000 {
                if ms % 3000 == 0 {
                    cells.changes(ms);
                }
                // As the loop has it: what it has read, and then what's due.
                if answered.is_some_and(|after| ms == 200 + after) {
                    cells.sized(ms);
                    cells.cell.closed();
                }
                if cells.at(ms).contains('a') {
                    asked.push(ms);
                }
            }
            // The later changes go by the first's fate: unanswered, the next has its second.
            let in_time = answered.is_some_and(|after| after <= 1000);
            let once_more: Vec<u64> = asked
                .iter()
                .copied()
                .filter(|at| at % 3000 != 200)
                .collect();
            let wanted = if in_time { 4200 } else { 1200 };
            assert_eq!(once_more, [wanted], "answered after {answered:?}");
            assert_eq!(asked.len(), 5, "each change once, and that: {answered:?}");
        }
    }

    /// Whenever the window changes a second time, with no answer to anything, a press waits for a
    /// second and a quarter at the most from when that change was to be asked about: not for
    /// what's left of the first one's time and then for its own.
    #[test]
    fn a_change_costs_no_more_than_its_own_time() {
        let mut longest = 0;
        for second in (1..1500).step_by(7) {
            let mut cells = Cells::new(true, true);
            cells.changes(0);
            let mut settled = 0;
            for ms in 0..3000 {
                if ms == second {
                    cells.changes(ms);
                }
                if cells.at(ms).contains('s') {
                    settled = ms;
                }
            }
            assert!(cells.cell.due.is_none() && cells.cell.out.is_empty());
            assert!(settled >= second + 450, "its whole wait: {second}");
            longest = longest.max(settled - (second + 200));
        }
        assert_eq!(longest, 1250);
    }

    /// The attributes lost behind a size are waited for as long as an answer is, from the size, and
    /// no longer than a question is out at all. A slow pair in its order is still gone by.
    #[test]
    fn a_size_waits_a_moment_for_what_closes_it() {
        for (size, ends) in [(300, 550), (940, 1190), (1150, 1200)] {
            let mut cells = Cells::new(true, true);
            cells.changes(0);
            assert_eq!(cells.at(200), "a");
            if size > 450 {
                assert_eq!(cells.at(450), "g");
            }
            assert!(!cells.sized(size));
            assert_eq!(cells.at(ends - 1), "");
            assert!(cells.cell.closes);
            assert_eq!(cells.at(ends), "s", "size at {size}");
            assert!(!cells.cell.closes);
            assert!(cells.cell.owes(), "the attributes may still come");
        }
        let mut cells = Cells::new(true, true);
        cells.changes(0);
        assert_eq!(cells.at(200), "a");
        assert_eq!(cells.at(450), "g");
        assert!(!cells.sized(800));
        assert_eq!(cells.at(1040), "");
        assert!(cells.cell.closed());
        assert!(cells.cell.closes);
    }

    /// Attributes with no size before them end it as well: the size behind them doesn't settle the
    /// window before the question's time is over, then or later.
    #[test]
    fn a_size_behind_the_attributes_has_its_whole_wait() {
        let mut cells = Cells::new(true, true);
        cells.changes(0);
        assert_eq!(cells.at(200), "a");
        assert!(!cells.cell.closed());
        assert!(!cells.sized(210));
        assert_eq!(cells.at(449), "");
        assert_eq!(cells.at(450), "s");
        cells.changes(1000);
        assert_eq!(cells.at(1200), "a", "the size alone");
        assert!(!cells.sized(1210));
        assert!(cells.cell.out().is_some(), "waited for as Cellix leaves");
        assert_eq!(cells.at(1450), "s");
    }

    /// A terminal that didn't close its answer as Cellix started settles by the size, and one more
    /// behind it takes nothing back.
    #[test]
    fn a_size_settles_where_nothing_closes_it() {
        let mut cells = Cells::new(true, false);
        cells.changes(0);
        assert_eq!(cells.at(200), "a");
        assert!(cells.sized(210) | cells.sized(210));
        assert_eq!(cells.at(1000), "");
        assert_eq!(cells.cell.wake(true), None);
    }

    /// A terminal that never said its size isn't asked, however often its window changes, and is
    /// settled as soon as it has come to rest.
    #[test]
    fn a_terminal_that_never_said_its_size_isnt_waited_for() {
        let mut cells = Cells::new(false, false);
        for ms in [0, 300, 600] {
            cells.changes(ms);
            assert_eq!(cells.at(ms + 199), "");
            assert_eq!(cells.at(ms + 200), "gs");
        }
    }

    /// Inside a paste it isn't asked, and nothing is woken for it: the paste's end does that.
    #[test]
    fn the_cell_is_asked_in_the_midst_of_nothing() {
        let mut cells = Cells::new(true, true);
        cells.changes(0);
        let now = cells.from + Duration::from_secs(1);
        let step = cells.cell.due(&mut Vec::new(), now, false).unwrap();
        assert_eq!(step, CellStep::default());
        assert_eq!(cells.cell.wake(false), None);
        assert!(cells.cell.wake(true).is_some());
        assert_eq!(cells.at(1001), "a");
    }

    /// One question at a time: wanted twice more meanwhile, it's asked once more, as the first is
    /// answered or its time is up.
    #[test]
    fn one_question_for_the_colour_is_out_at_a_time() {
        for answered in [true, false] {
            let mut asking = Asking::new(Multiplexer::None, false);
            assert_eq!(asking.at(0, true), "", "not wanted");
            asking.asked.want();
            assert_eq!(asking.at(0, true), COLOUR);
            assert_eq!(asking.asked.wake(), None, "nothing follows");
            asking.asked.want();
            asking.asked.want();
            assert_eq!(asking.at(100, true), "");
            assert!(asking.asked.wake().is_some());
            let next = if answered { 100 } else { 250 };
            if answered {
                asking.asked.colour_came();
            }
            assert_eq!(asking.at(next, true), COLOUR);
            assert_eq!(asking.at(next + 250, true), "");
        }
    }

    /// Inside a paste or a message nothing is asked, and it is once that has ended.
    #[test]
    fn the_colour_is_asked_in_the_midst_of_nothing() {
        let mut asking = Asking::new(Multiplexer::None, false);
        asking.asked.want();
        assert_eq!(asking.at(0, false), "");
        assert_eq!(asking.at(60_000, false), "");
        assert_eq!(asking.asked.wake(), None, "the input wakes the loop");
        assert_eq!(asking.at(60_001, true), COLOUR);
    }

    /// Tmux is asked once the terminal has told it, which a cell's size says, or hasn't in time.
    #[test]
    fn tmux_is_asked_once_the_terminal_has_told_it() {
        for told in [true, false] {
            let mut asking = Asking::new(Multiplexer::Tmux, true);
            asking.asked.want();
            assert_eq!(asking.at(0, true), REFRESH);
            asking.asked.colour_came();
            assert_eq!(
                asking.at(249, true),
                "",
                "a colour from before says nothing"
            );
            assert!(asking.asked.wake().is_some());
            let next = if told { 250 } else { 750 };
            if told {
                asking.asked.size_came();
            }
            assert_eq!(asking.at(next, true), COLOUR);
            asking.asked.size_came();
            assert_eq!(asking.at(next + 1, true), "");
        }
        // Without passthrough it answers from what it knows.
        let mut asking = Asking::new(Multiplexer::Tmux, false);
        asking.asked.want();
        assert_eq!(asking.at(0, true), COLOUR);
    }
}
