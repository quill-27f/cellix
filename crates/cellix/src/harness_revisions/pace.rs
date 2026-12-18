//! How the person wants the harness's work paced: take the time it needs, or finish fast,
//! and any time limit to plan around. Agents are told it with their work and, as it goes, how
//! long they've been at it. Until 17 December 2026 they were told only to start "at once",
//! which says nothing of whether to be quick or thorough; a harness that shows a model the
//! time it has and the time gone lets it pace itself (Anthropic's "Unhobbling agent
//! harnesses"), where a hidden or undersized limit makes it stop early.
use super::{History, invalid, update};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// The longest limit the page offers, a working day: past it, there's no limit to plan for.
pub const LONGEST_MINUTES: u32 = 8 * 60;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Take the time the work needs: the default, as the person's projects mostly want work
    /// done right more than done soon.
    #[default]
    Thorough,
    /// Finish fast: the smallest change that meets the criteria.
    Fast,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pace {
    pub mode: Mode,
    /// Minutes to plan the whole of a piece of work around, if the person set one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_minutes: Option<u32>,
}

impl History {
    /// The pace the person chose, or the default: take the time needed, no limit.
    pub fn pace(&self) -> Pace {
        self.pace.unwrap_or_default()
    }
}

/// Records the person's choice of pace for the harness's work from now on.
pub fn set(root: &Path, pace: Pace) -> io::Result<()> {
    if pace
        .limit_minutes
        .is_some_and(|m| m == 0 || m > LONGEST_MINUTES)
    {
        return Err(invalid(format!(
            "a time limit is 1 to {LONGEST_MINUTES} minutes"
        )));
    }
    update(root, |history| {
        if history.head().is_none() {
            return Err(invalid("approve a project harness first"));
        }
        if history.pace() == pace {
            return Ok(false);
        }
        history.pace = (pace != Pace::default()).then_some(pace);
        history.schema_version = history.schema_version.max(13);
        Ok(true)
    })
}

/// A length of time as the person says it: "40 min", "2 h", "1 h 15 min".
pub fn span(minutes: u64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// Seconds since 1970, for how long work has been out.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// What an agent is told of its pace, with how long it's been at the work where that's known.
pub fn words(pace: Pace, elapsed_minutes: Option<u64>) -> String {
    let mut out = match pace.mode {
        Mode::Thorough => "Pace: the person asks you to take the time the work needs.".to_string(),
        Mode::Fast => "Pace: the person wants this finished fast: make the smallest change that \
                       meets the criteria, and say what you left for later."
            .to_string(),
    };
    match (pace.limit_minutes, elapsed_minutes) {
        (Some(limit), Some(gone)) => out.push_str(&format!(
            " Plan for {} in all; {} of it has gone.",
            span(limit.into()),
            span(gone)
        )),
        (Some(limit), None) => out.push_str(&format!(" Plan for {} in all.", span(limit.into()))),
        (None, Some(gone)) => out.push_str(&format!(
            " There's no time limit; you've been on it {}.",
            span(gone)
        )),
        (None, None) => out.push_str(" There's no time limit."),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An agent is told whether to be quick or thorough, the limit to plan for and, as it
    /// goes, how much of it has gone.
    #[test]
    fn an_agent_is_told_its_pace_and_the_time_gone() {
        assert_eq!(
            words(Pace::default(), None),
            "Pace: the person asks you to take the time the work needs. There's no time limit."
        );
        let fast = Pace {
            mode: Mode::Fast,
            limit_minutes: Some(90),
        };
        assert_eq!(
            words(fast, Some(40)),
            "Pace: the person wants this finished fast: make the smallest change that meets the \
             criteria, and say what you left for later. Plan for 1 h 30 min in all; 40 min of it \
             has gone."
        );
        assert!(words(Pace::default(), Some(125)).ends_with("you've been on it 2 h 5 min."));
        assert_eq!(span(120), "2 h");
    }
}
