//! What an agent is doing, as its hooks report it: the values a window shows of a running
//! agent. cellix-agent hears them and re-exports these.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentState {
    Working,
    NeedsYou,
    Idle,
    Ended,
}

/// What an agent is doing, as its hooks report it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentEvent {
    pub session: String,
    pub agent: String,
    pub state: AgentState,
    pub detail: String,
    pub folder: String,
    /// The agent's process, so news from one that has since gone can be let go. Hooks from
    /// before it was sent, and Windows, leave it out.
    #[serde(default)]
    pub pid: Option<u32>,
    /// Where the agent keeps this session's transcript, when its hook says.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub transcript: String,
    /// The name Cellix gave the session it runs in, which other agents reach it by.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// What the person asked, as its prompt hook saw it: the first line, cut short. A tab
    /// whose agent's own title is only its program's name goes by the first one it hears.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prompt: String,
    /// Which of the agent's workers this is about, where its hooks tell them apart: `""` for
    /// the agent itself, a helper's id for one it started (Claude Code's subagents), and
    /// nothing for news about the whole session, such as a prompt or the end of a turn. One
    /// worker's tool finishing doesn't answer what another is asking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}
