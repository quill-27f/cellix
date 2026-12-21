//! What a notification wants from the person, at a glance (#127, the person's pick of the
//! options, C): approval to give, a question to answer, something that failed, something
//! done. Each has one colour from the theme, one verb in a pill, and a shape of its own, so the
//! four differ without colour too; the same in Desktop, a pixel terminal and the cell tier.
use cellix_render::{Icon, Rgb};

use crate::theme::Theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Want {
    Approval,
    Question,
    Failed,
    Done,
}

impl Want {
    pub const ALL: [Want; 4] = [Self::Approval, Self::Question, Self::Failed, Self::Done];

    /// What a notification's kind wants, by the kind's name on the wire (`InboxKind`'s,
    /// as Desktop holds it). One it doesn't know is news, as done.
    pub fn of_kind(name: &str) -> Self {
        match name {
            "Permission" | "permission" | "Plan" | "plan" => Self::Approval,
            "Question" | "question" | "Compass" | "compass" | "Clash" | "clash" => Self::Question,
            "TestFailed" | "test_failed" => Self::Failed,
            _ => Self::Done,
        }
    }

    /// The colour it's said in.
    pub fn colour(self, theme: &Theme) -> Rgb {
        match self {
            Self::Approval => theme.approval,
            // Whatever needs the person is amber; a question has its shape and verb.
            Self::Question => theme.approval,
            Self::Failed => theme.deleted(),
            Self::Done => theme.inserted(),
        }
    }

    /// What its pill says to do, in capitals.
    pub fn verb(self) -> &'static str {
        match self {
            Self::Approval => "APPROVE",
            Self::Question => "ANSWER",
            Self::Failed => "FAILED",
            Self::Done => "DONE",
        }
    }

    /// What it is, in words: a system notification's title starts with it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Approval => "Needs approval",
            Self::Question => "Question",
            Self::Failed => "Failed",
            Self::Done => "Done",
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
        }
    }

    /// Its shape on a tab, where a dot stood: no wider than the dot.
    pub fn mark_icon(self) -> Icon {
        match self {
            Self::Approval => Icon::MarkApproval,
            Self::Question => Icon::MarkQuestion,
            Self::Failed => Icon::MarkFailed,
            Self::Done => Icon::MarkDone,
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

    #[test]
    fn kinds_on_the_wire_map_to_what_they_want() {
        assert_eq!(Want::of_kind("Permission"), Want::Approval);
        assert_eq!(Want::of_kind("Plan"), Want::Approval);
        assert_eq!(Want::of_kind("Question"), Want::Question);
        assert_eq!(Want::of_kind("TestFailed"), Want::Failed);
        // Nothing has failed when two agents will clash, and a Compass decision is for the
        // person to answer, not to approve: both are for them to decide, so ANSWER.
        assert_eq!(Want::of_kind("Clash"), Want::Question);
        assert_eq!(Want::of_kind("Compass"), Want::Question);
        assert_eq!(Want::of_kind("Finished"), Want::Done);
        assert_eq!(Want::of_kind("Reply"), Want::Done);
        assert_eq!(Want::of_kind("Unknown"), Want::Done);
    }
}
