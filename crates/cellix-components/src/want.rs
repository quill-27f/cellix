//! What a notification wants from the person, at a glance (#127, the person's pick of the
//! options, C): approval to give, a question to answer, something that failed, something
//! done, something to know. Each has one colour, one verb in a pill, and a shape of its own, so
//! they differ without colour too; the same in Desktop, a pixel terminal and the cell tier.
use cellix_render::{Bounds, Font, Grid, Icon, Measure, Rgb, Style};

use crate::theme::Theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Want {
    Approval,
    Question,
    Failed,
    Done,
    /// Something to know, which holds nobody up: two agents want one port.
    Notice,
}

impl Want {
    pub const ALL: [Want; 5] = [
        Self::Approval,
        Self::Question,
        Self::Failed,
        Self::Done,
        Self::Notice,
    ];

    /// Whether it needs the person, or is news: something stands still until they act. The one
    /// place that's decided, for the workspace's bar and bell and for Desktop's alike: each had
    /// a list of its own, and the bar counted what Desktop's row called done (#287).
    pub fn needs_you(self) -> bool {
        matches!(self, Self::Approval | Self::Question)
    }

    /// What a notification's kind wants, by the kind's name on the wire (`InboxKind`'s,
    /// as Desktop holds it). One it doesn't know is news, as done.
    pub fn of_kind(name: &str) -> Self {
        match name {
            "Permission" | "permission" | "Plan" | "plan" => Self::Approval,
            "Question" | "question" | "Compass" | "compass" => Self::Question,
            "Clash" | "clash" => Self::Notice,
            "TestFailed" | "test_failed" => Self::Failed,
            _ => Self::Done,
        }
    }

    /// The same for a row, whose key can say that it's a note though its kind is a finished
    /// turn's (`InboxItem::is_note`).
    pub fn of_row(name: &str, key: Option<&str>) -> Self {
        match key.is_some_and(cellix_wire::InboxItem::is_note) {
            true => Self::Notice,
            false => Self::of_kind(name),
        }
    }

    /// The colour it's said in.
    pub fn colour(self, theme: &Theme) -> Rgb {
        match self {
            Self::Approval => theme.approval,
            // Whatever needs the person is amber; a question has its shape and verb.
            Self::Question => theme.approval,
            // As strong as the amber and the green beside it: the dark sheet's red for words,
            // #DC8C95, was a pale pink as a pill's fill (#154).
            Self::Failed if !theme.is_light() => Rgb(0xEC, 0x5F, 0x6B),
            Self::Failed => theme.deleted(),
            Self::Done => theme.inserted(),
            // The news colour's hue, as strong as the others: the accent itself was a pale
            // lavender as a pill's fill (#287).
            Self::Notice if !theme.is_light() => Rgb(0x9D, 0x78, 0xF2),
            Self::Notice => Rgb(0x5E, 0x2B, 0xB5),
        }
    }

    /// What its pill says to do, in capitals.
    pub fn verb(self) -> &'static str {
        match self {
            Self::Approval => "APPROVE",
            Self::Question => "ANSWER",
            Self::Failed => "FAILED",
            Self::Done => "DONE",
            Self::Notice => "NOTE",
        }
    }

    /// What it is, in words: a system notification's title starts with it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Approval => "Needs approval",
            Self::Question => "Question",
            Self::Failed => "Failed",
            Self::Done => "Done",
            Self::Notice => "Note",
        }
    }

    /// Its shape where there are pictures: a ring round a dot, a question mark, a cross, a
    /// tick.
    pub fn icon(self) -> Icon {
        match self {
            Self::Approval => Icon::RadioOn,
            Self::Question => Icon::Question,
            Self::Failed => Icon::CircleX,
            Self::Done => Icon::CircleCheck,
            Self::Notice => Icon::Ports,
        }
    }

    /// Its shape on a tab, where a dot stood: no wider than the dot.
    pub fn mark_icon(self) -> Icon {
        match self {
            Self::Approval => Icon::MarkApproval,
            Self::Question => Icon::MarkQuestion,
            Self::Failed => Icon::MarkFailed,
            Self::Done => Icon::MarkDone,
            // No tab wears it.
            Self::Notice => Icon::Ports,
        }
    }

    /// Its shape on the cell tier, as a character; a plain console's font gets `* ? x V`
    /// for them (`console::symbol`).
    pub fn mark(self) -> &'static str {
        match self {
            Self::Approval => "◉",
            Self::Question => "?",
            Self::Failed => "✗",
            Self::Done => "✓",
            Self::Notice => "!",
        }
    }

    /// The words on its pill: whichever of the sheet's ground and text reads better on its
    /// colour.
    pub fn ink(self, theme: &Theme) -> Rgb {
        let fill = self.colour(theme);
        let (ground, text) = (theme.text.bg, theme.text.fg);
        if crate::theme::contrast(ground, fill) >= crate::theme::contrast(text, fill) {
            ground
        } else {
            text
        }
    }
}

/// The most of what waits that a workspace's list is sent and shown with, in all.
pub const LISTED: usize = 100;

/// Of `items`, oldest first, the `LISTED` that are listed, in the order they came: what `needs`
/// the person before any news, and the newest news in the room that leaves. A hundred finished
/// turns had pushed an ask off the list, which read as answered while its workspace went on
/// counting it (#287). Of more asks than `LISTED`, the newest are listed, with no news; the
/// workspace's own bar still counts them all.
pub fn listed<T>(items: &[T], needs: impl Fn(&T) -> bool) -> Vec<&T> {
    let asks = items.iter().filter(|item| needs(item)).count();
    let news = items.len() - asks;
    let mut asks_over = asks.saturating_sub(LISTED);
    let mut news_over = news.saturating_sub(LISTED.saturating_sub(asks));
    (items.iter())
        .filter(|item| {
            let over = if needs(item) {
                &mut asks_over
            } else {
                &mut news_over
            };
            let kept = *over == 0;
            *over -= usize::from(!kept);
            kept
        })
        .collect()
}

/// One thing that waits in a workspace, as its Notifications have it: what `line` reads.
#[derive(Clone, Copy, Debug)]
pub struct Waiting<'a> {
    /// Its kind's name on the wire, as `of_kind` takes it.
    pub kind: &'a str,
    /// The key it waits under, where the window has it.
    pub key: Option<&'a str>,
    /// What it says, as its Notifications row says it.
    pub title: &'a str,
    /// The agent that asks, where it's known.
    pub who: Option<&'a str>,
    /// How long ago, in seconds.
    pub age: u64,
    /// Whether it still stands: an ask not yet answered, a run that hasn't passed since.
    pub current: bool,
    /// Whether the person has seen it: read, there or in its workspace.
    pub seen: bool,
}

/// The one line under a workspace's name, in Desktop's sidebar and the terminal's strip
/// (#171): what it wants, said long where there's room and short where there isn't, and
/// whether its row is tinted while it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub want: Want,
    pub long: String,
    pub short: String,
    /// Tinted while it waits on the person or failed; done is news, and stays calm.
    pub tint: bool,
}

/// What a workspace's line says, the first that's true winning: an agent that needs the
/// person, the oldest named; a run that failed; a turn finished and not seen. None where
/// none is, and the row says what it said before. One function, so the sidebar, the bell
/// and the Notifications page read one list and can't disagree.
pub fn line(waiting: &[Waiting]) -> Option<Line> {
    let wants = |w: &Waiting| Want::of_row(w.kind, w.key);
    let mut asking: Vec<&Waiting> = (waiting.iter())
        .filter(|w| w.current && wants(w).needs_you())
        .collect();
    asking.sort_by_key(|w| std::cmp::Reverse(w.age));
    if let Some(first) = asking.first() {
        let more = asking.len() - 1;
        let (long, short) = match (first.who, more) {
            (Some(who), 0) => (first.title.to_string(), format!("{who} needs you")),
            (None, 0) => (first.title.to_string(), "Needs you".to_string()),
            (Some(who), more) => (
                format!("{who} and {more} more need you"),
                format!("{who} + {more} need you"),
            ),
            (None, more) => {
                let all = format!("{} agents need you", more + 1);
                (all.clone(), all)
            }
        };
        return Some(Line {
            want: wants(first),
            long,
            short,
            tint: true,
        });
    }
    if let Some(failed) = (waiting.iter()).find(|w| w.current && wants(w) == Want::Failed) {
        return Some(Line {
            want: Want::Failed,
            long: failed.title.to_string(),
            short: "Failed".to_string(),
            tint: true,
        });
    }
    let done = (waiting.iter())
        .filter(|w| !w.seen && matches!(wants(w), Want::Done | Want::Notice))
        .min_by_key(|w| w.age)?;
    if wants(done) == Want::Notice {
        return Some(Line {
            want: Want::Notice,
            long: done.title.to_string(),
            short: "Note".to_string(),
            tint: false,
        });
    }
    Some(Line {
        want: Want::Done,
        long: format!("{} · {}", done.title, ago(done.age)),
        // "Done 4m ago": "4m" alone read as a duration (the tour's review).
        short: match done.age {
            0..60 => "Done just now".to_string(),
            age => format!("Done {} ago", ago_short(age)),
        },
        tint: false,
    })
}

/// How long ago, in words.
fn ago(seconds: u64) -> String {
    match seconds {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86400 => format!("{} h ago", seconds / 3600),
        _ => format!("{} d ago", seconds / 86400),
    }
}

/// How long ago, as a chip has room for.
fn ago_short(seconds: u64) -> String {
    match seconds {
        0..60 => "just now".into(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86400),
    }
}

/// The size of a pill's verb, of the words'.
const PILL_WORDS: u8 = 72;

/// What a notification wants of the person as a pill of its colour, its shape and its verb in
/// it (#127). Every pill is as wide as the widest verb's, so the titles after them line up,
/// and keeps more than 8 px of air before its shape and after its verb.
pub struct WantPill {
    want: Want,
    x: u16,
    left: f32,
    /// Columns it takes, the title starting a column after.
    pub cells: u16,
    wide: f32,
    /// What it says, its want's verb unless `saying` gave it another.
    verb: &'static str,
    /// How wide that verb is, where the pill is painted.
    verb_width: f32,
    in_cells: bool,
}

/// The pill of `want` from `left`, which may fall between columns, as the Agents list stands
/// it at its row's end, saying its want's verb.
pub fn want_pill_at(measure: &dyn Measure, left: f32, want: Want) -> WantPill {
    let x = left.floor() as u16;
    if measure.in_cells() {
        let most = Want::ALL.iter().map(|w| w.verb().len()).max().unwrap_or(0) as u16;
        return WantPill {
            want,
            x,
            left,
            cells: most + 2,
            wide: f32::from(most + 2),
            verb: want.verb(),
            verb_width: 0.0,
            in_cells: true,
        };
    }
    let verbs = (Want::ALL.iter())
        .map(|w| measure.width(w.verb(), font(PILL_WORDS, false)))
        .fold(0.0, f32::max);
    // Air, the shape, a gap, the verb, air.
    let wide = PILL_AIR + PILL_SHAPE + PILL_GAP + verbs + PILL_AIR;
    WantPill {
        want,
        x,
        left,
        // Up to the column its end falls in, from the one its start does.
        cells: (left + wide).ceil() as u16 - x,
        wide,
        verb: want.verb(),
        verb_width: measure.width(want.verb(), font(PILL_WORDS, false)),
        in_cells: false,
    }
}

/// What a Notifications row that would say APPROVE says while no row may Allow: nothing on
/// the list approves (claude-1 on ui-expert's review of #172's scenes, for 0.40).
const ASKS: &str = "ASKS";

/// Columns of air either end of a pill, the shape's and the gap after it.
const PILL_AIR: f32 = 0.7;
const PILL_SHAPE: f32 = 1.0;
const PILL_GAP: f32 = 0.35;

/// The word a request's pill says: APPROVE where a row may Allow, else ASKS, as nothing in
/// the list approves (#154: the Agents list says what Notifications says).
pub fn approval_word(allows: bool) -> &'static str {
    if allows { Want::Approval.verb() } else { ASKS }
}

/// The pill a notification wanting `want` wears, from `left`, in the word `approval_word`
/// gives a request: Notifications' rows and the Agents list's both wear it (#154).
pub fn said_pill(measure: &dyn Measure, left: f32, want: Want, allows: bool) -> WantPill {
    let pill = want_pill_at(measure, left, want);
    if want == Want::Approval {
        pill.saying(approval_word(allows), measure)
    } else {
        pill
    }
}

impl WantPill {
    /// The cells its shape, a space and its verb take on the cell tier.
    pub fn said_cells(&self) -> f32 {
        self.verb.chars().count() as f32 + 2.0
    }

    /// The pill saying `verb` in its want's place, no wider: the pill keeps the width the
    /// longest verb needs, so titles stay in line.
    fn saying(self, verb: &'static str, measure: &dyn Measure) -> Self {
        let verb_width = if self.in_cells {
            0.0
        } else {
            measure.width(verb, font(PILL_WORDS, false))
        };
        Self {
            verb,
            verb_width,
            ..self
        }
    }

    /// How wide it is, in columns.
    pub fn width(&self) -> f32 {
        self.wide
    }

    pub fn draw(&self, grid: &mut Grid, y: u16, theme: &Theme, ground: Rgb) {
        let colour = self.want.colour(theme);
        let left = self.left;
        if self.in_cells {
            // A console's font: the shape's character and the verb, in its colour.
            let style = Style {
                fg: colour,
                bg: ground,
                bold: true,
                ..theme.text
            };
            let said = format!("{} {}", self.want.mark(), self.verb);
            grid.put_str(self.x, y, &said, style, self.x + self.cells);
            return;
        }
        // Tall enough that its words keep 8 px over and under them on the terminal's line.
        let bounds = Bounds::cells(left, f32::from(y) + 0.1, self.wide, 0.8);
        grid.panel(bounds, 50, Some(colour), None);
        let ink = self.want.ink(theme);
        // The shape as the tabs and Desktop draw it, a disc with its mark cut out, about the
        // verb's height (the ui-expert's review: an outline the capitals' size read apart).
        let side = 0.72;
        // The shape and the verb stand in the middle of the pill, which is as wide as the
        // longest verb needs: as much air before the shape as after this verb, not all the
        // spare room on the right (the ui-expert's review of 0.39: FAILED 15 and 40 px, DONE
        // 15 and 50).
        let gap = (PILL_SHAPE - side) / 2.0 + PILL_GAP;
        let own = self.verb_width.max(0.0);
        let start = left + (self.wide - (side + gap + own)) / 2.0;
        let middle = start + side / 2.0;
        grid.paint.push(cellix_render::Paint::Icon {
            bounds: Bounds::cells(
                middle - side,
                f32::from(y) + 0.5 - side / 2.0,
                side * 2.0,
                side,
            ),
            icon: self.want.mark_icon(),
            color: ink,
        });
        let words = start + side + gap;
        // Its cells keep the row's own ground: in the pill's colour, they painted a square
        // block over the round pill (the ui-expert's review of #127).
        let style = Style {
            fg: ink,
            bg: ground,
            bold: false,
            ..theme.text
        };
        grid.label_at(
            words,
            words.floor() as u16,
            y,
            self.verb,
            style,
            self.x + self.cells,
            PILL_WORDS,
        );
    }
}

fn font(size: u8, bold: bool) -> Font {
    Font {
        size,
        bold,
        ..Font::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::contrast;

    /// Every kind reads in both themes: the pill's words on its colour at 4.5 to 1 at least,
    /// as small text needs, and the shape on the sheet and the sidebar at 3 to 1, as a
    /// control's mark does. Approval's amber is apart from failure's red.
    #[test]
    fn each_kind_reads_on_its_pill_and_its_ground_in_both_themes() {
        for name in ["dark", "light"] {
            let theme = Theme::named(Some(name));
            for want in Want::ALL {
                let fill = want.colour(&theme);
                let words = contrast(want.ink(&theme), fill);
                assert!(
                    words >= 4.5,
                    "{name} {want:?}: words {words:.2} to 1 on the pill"
                );
                for (ground, place) in [(theme.text.bg, "sheet"), (theme.sidebar.bg, "sidebar")] {
                    let mark = contrast(fill, ground);
                    assert!(
                        mark >= 3.0,
                        "{name} {want:?}: {mark:.2} to 1 on the {place}"
                    );
                }
            }
            let (amber, red) = (Want::Approval.colour(&theme), Want::Failed.colour(&theme));
            let apart = (i32::from(amber.0) - i32::from(red.0)).abs()
                + (i32::from(amber.1) - i32::from(red.1)).abs()
                + (i32::from(amber.2) - i32::from(red.2)).abs();
            assert!(
                apart > 120,
                "{name}: approval {amber:?} too near failed {red:?}"
            );
        }
    }

    /// Whatever needs the person is amber, a question as an approval is, told apart by its
    /// shape and its verb; red is for a failure alone (the person, 2026-12-19).
    #[test]
    fn what_needs_the_person_is_amber_and_only_a_failure_is_red() {
        for name in ["dark", "light"] {
            let theme = Theme::named(Some(name));
            assert_eq!(Want::Approval.colour(&theme), theme.approval);
            assert_eq!(Want::Question.colour(&theme), theme.approval, "{name}");
            assert_ne!(Want::Question.colour(&theme), Want::Failed.colour(&theme));
            assert_ne!(Want::Question.icon(), Want::Approval.icon());
            assert_ne!(Want::Question.verb(), Want::Approval.verb());
        }
    }

    /// The pills are as strong as one another (#154): FAILED's red was #DC8C95 on the dark
    /// sheet, paler than the amber and the green beside it. Each fill's saturation is within
    /// a quarter of the strongest's, and a red is at least half saturated.
    #[test]
    fn no_pill_is_paler_than_the_others() {
        let saturation = |c: cellix_render::Rgb| {
            let (hi, lo) = (c.0.max(c.1).max(c.2), c.0.min(c.1).min(c.2));
            f32::from(hi - lo) / f32::from(hi.max(1))
        };
        for name in ["dark", "light"] {
            let theme = Theme::named(Some(name));
            let strengths: Vec<f32> = Want::ALL
                .iter()
                .map(|w| saturation(w.colour(&theme)))
                .collect();
            let most = strengths.iter().copied().fold(0.0, f32::max);
            for (want, s) in Want::ALL.iter().zip(&strengths) {
                assert!(
                    most - s <= 0.25,
                    "{name} {want:?}: {s:.2} saturated against the strongest's {most:.2}"
                );
            }
            assert!(saturation(Want::Failed.colour(&theme)) >= 0.5, "{name}");
        }
    }

    #[test]
    fn kinds_on_the_wire_map_to_what_they_want() {
        assert_eq!(Want::of_kind("Permission"), Want::Approval);
        assert_eq!(Want::of_kind("Plan"), Want::Approval);
        assert_eq!(Want::of_kind("Question"), Want::Question);
        assert_eq!(Want::of_kind("TestFailed"), Want::Failed);
        // Nothing has failed when two agents will clash, and no agent waits on the person over
        // it: it's to know (the person, 2026-12-24, #287). A Compass decision is for them to
        // answer, not to approve, so ANSWER.
        assert_eq!(Want::of_kind("Clash"), Want::Notice);
        assert_eq!(Want::of_kind("Compass"), Want::Question);
        assert_eq!(Want::of_kind("Finished"), Want::Done);
        assert_eq!(Want::of_kind("Reply"), Want::Done);
        assert_eq!(Want::of_kind("Unknown"), Want::Done);
        // A kernel that may still run is news of its own, though its kind is a finished turn's.
        assert_eq!(Want::of_row("Finished", Some("kernel:7")), Want::Notice);
        assert_eq!(Want::of_row("Finished", Some("done:7")), Want::Done);
        assert_eq!(Want::of_row("Permission", None), Want::Approval);
    }

    #[test]
    fn news_never_pushes_out_what_needs_the_person() {
        let asks = |item: &(&str, usize)| item.0 == "ask";
        let mut items = vec![("ask", 0)];
        items.extend((1..=LISTED + 20).map(|n| ("news", n)));
        let few = listed(&items, asks);
        assert_eq!(few.len(), LISTED, "a hundred in all");
        assert_eq!(*few[0], ("ask", 0));
        assert_eq!(*few[1], ("news", 22), "the newest news, in its order");
        assert_eq!(*few[LISTED - 1], ("news", LISTED + 20));
        // More asks than are listed: the newest of them, and no news.
        items.extend((0..LISTED + 5).map(|n| ("ask", 1000 + n)));
        let many = listed(&items, asks);
        assert_eq!(many.len(), LISTED);
        assert!(many.iter().all(|item| asks(item)), "no news among them");
        assert_eq!(*many[0], ("ask", 1005));
        assert_eq!(*many[LISTED - 1], ("ask", 1000 + LISTED + 4));
        // Few enough, all are.
        assert_eq!(listed(&items[..LISTED], asks).len(), LISTED);
    }

    fn waiting<'a>(kind: &'a str, title: &'a str, who: Option<&'a str>, age: u64) -> Waiting<'a> {
        Waiting {
            kind,
            key: None,
            title,
            who,
            age,
            current: true,
            seen: false,
        }
    }

    /// The first that's true wins: needs you, then failed, then done and not seen; several
    /// asks name the oldest; what's answered, passed or seen says nothing (#171).
    #[test]
    fn a_workspaces_line_says_the_first_thing_it_wants() {
        let ask = waiting(
            "Permission",
            "Claude asks to run cargo publish",
            Some("Claude 2"),
            90,
        );
        let question = waiting(
            "Question",
            "Codex asks: keep the old schema?",
            Some("Codex"),
            30,
        );
        let failed = waiting("TestFailed", "1 of 14 tests failed", None, 60);
        let done = waiting("Finished", "Claude 1 finished its turn", None, 240);
        let all = [done, failed, question, ask];
        let said = line(&all).unwrap();
        assert_eq!(said.want, Want::Approval);
        assert_eq!(said.long, "Claude 2 and 1 more need you");
        assert_eq!(said.short, "Claude 2 + 1 need you");
        assert!(said.tint);
        let one = line(&[done, question]).unwrap();
        assert_eq!(
            (one.want, one.long.as_str(), one.short.as_str()),
            (
                Want::Question,
                "Codex asks: keep the old schema?",
                "Codex needs you"
            )
        );
        let answered = Waiting {
            current: false,
            ..ask
        };
        let said = line(&[answered, done, failed]).unwrap();
        assert_eq!(
            (said.want, said.long.as_str(), said.tint),
            (Want::Failed, "1 of 14 tests failed", true)
        );
        let passed = Waiting {
            current: false,
            ..failed
        };
        let said = line(&[answered, passed, done]).unwrap();
        assert_eq!(
            (
                said.want,
                said.long.as_str(),
                said.short.as_str(),
                said.tint
            ),
            (
                Want::Done,
                "Claude 1 finished its turn · 4 min ago",
                "Done 4m ago",
                false
            )
        );
        let seen = Waiting { seen: true, ..done };
        assert_eq!(line(&[answered, passed, seen]), None);
        assert_eq!(line(&[]), None);
    }
}
