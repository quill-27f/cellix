//! What an agent asks as it wants to start another, for the card that asks the person (1.107).

use serde::{Deserialize, Serialize};

/// First window with the card.
pub const SINCE: u16 = 107;

/// The most letters of its title, and of its task, that are sent. The card shows fewer, and
/// says where it cuts them.
const MOST: usize = 4_000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consent {
    /// Which question it is: an answer names it, so one for another is never given to it.
    pub card: String,
    /// Who wants to start what.
    pub title: String,
    /// The tab of the agent that asks, where its name says more than the title does.
    pub tab: Option<String>,
    /// The program whose mark it wears.
    pub like: String,
    /// The name it starts as, and its task in quotes.
    pub quoted: String,
    /// What starting it means.
    pub note: String,
}

impl Consent {
    /// As it's sent: a very long title keeps its start and its end, and a task its start,
    /// each marked where it's cut, as the card cuts them.
    pub fn trimmed(mut self) -> Self {
        let letters: Vec<char> = self.title.chars().collect();
        if letters.len() > MOST {
            let half = MOST / 2;
            let start: String = letters[..half].iter().collect();
            let end: String = letters[letters.len() - half..].iter().collect();
            self.title = format!("{start}…{end}");
        }
        if self.quoted.chars().count() > MOST {
            let start: String = self.quoted.chars().take(MOST).collect();
            self.quoted = format!("{start}…\"");
        }
        self
    }
}

/// The person's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    Deny,
    Always,
    Allow,
}
