//! A side question on a selection, private to the asking connection (1.107).
use serde::{Deserialize, Serialize};

/// The command lines that can answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cli {
    Claude,
    Codex,
    Gemini,
}

impl Cli {
    /// In the order they're tried where nothing else says.
    pub const ALL: [Cli; 3] = [Cli::Claude, Cli::Codex, Cli::Gemini];

    pub fn program(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Codex => "codex",
            Cli::Gemini => "gemini",
        }
    }

    /// As Cellix names it elsewhere.
    pub fn name(self) -> &'static str {
        match self {
            Cli::Claude => "Claude Code",
            Cli::Codex => "Codex",
            Cli::Gemini => "Gemini CLI",
        }
    }

    /// The `ask_agent` setting's words for it.
    pub fn from_setting(word: &str) -> Option<Cli> {
        match word.trim().to_lowercase().as_str() {
            "claude" | "claude-code" | "claude code" => Some(Cli::Claude),
            "codex" => Some(Cli::Codex),
            "gemini" | "gemini-cli" | "gemini cli" => Some(Cli::Gemini),
            _ => None,
        }
    }

    /// The kind of an agent's tab, by the name Cellix gives agents ("Claude Code", "Gemini").
    pub fn from_agent(name: &str) -> Option<Cli> {
        match name {
            "Claude Code" => Some(Cli::Claude),
            "Codex" => Some(Cli::Codex),
            "Gemini" | "Gemini CLI" => Some(Cli::Gemini),
            _ => None,
        }
    }

    /// Whether a conversation of its own can be copied to ask in, leaving the original as it
    /// was. Claude Code's `--fork-session`.
    pub fn copies(self) -> bool {
        self == Cli::Claude
    }

    /// Whether the agent can be given a picture to look at. Claude Code's Read tool reads an
    /// image file; Codex and Gemini CLI are given words only, so a PDF region goes to them as
    /// the page's words, or not at all on a scan.
    pub fn accepts_images(self) -> bool {
        self == Cli::Claude
    }
}

pub const QUICK: [(&str, &str); 3] = [
    ("Explain", "Explain this, as it's meant here."),
    ("Define", "Define this term, as it's used here."),
    ("Simplify", "Say this more simply."),
];

pub const SINCE: u16 = 107;
pub const SELECTION: u64 = 1024 * 1024;
pub const QUESTION: usize = 8 * 1024;
pub const ANSWER: usize = 256 * 1024;
pub const PIECE: usize = 16 * 1024;

/// Output selected in a program's tab, in the words its window showed (1.107).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    pub text: String,
    /// The line the selection starts on, and the numbering it's in: the host finds the command
    /// that printed it there.
    pub line: u32,
    pub epoch: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    /// Resolve the host's default agent while the local field is already usable.
    Agent,
    Integrations,
    Open {
        turn: u64,
        address: String,
    },
    /// Only a completed turn on this link can become a comment.
    Comment {
        turn: u64,
    },
    Start {
        /// The serial of the offer. The session itself stays on the host.
        copy_of: Option<u64>,
        from: u64,
        to: u64,
        question: String,
    },
    /// About a PDF's page, counting from one: the words picked there, a region with none, or
    /// the page whole where there's neither. The host reads the page itself.
    Page {
        page: u32,
        quote: String,
        region: Option<[f32; 4]>,
        question: String,
    },
    /// Keep a completed turn about a PDF in its Document Notes.
    Keep {
        turn: u64,
    },
    Follow {
        turn: u64,
        question: String,
    },
    /// About output; the act's target is its program.
    Output {
        output: Output,
        question: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    /// Serial of the request on this connection only.
    pub turn: u64,
    pub event: Event,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    Agent {
        cli: Result<Cli, Option<Cli>>,
        copy: bool,
    },
    Comment(u32),
    /// Kept in the document's Notes, and the words that say so.
    Kept(String),
    /// Cellix answered itself: the page is a picture, and no agent was asked.
    Local,
    Started(Cli),
    Doing(String),
    /// Replace the suffix starting at this UTF-8 byte. Zero starts an answer over.
    Text {
        at: u32,
        words: String,
    },
    Done,
    Failed {
        why: String,
        sign_in: bool,
    },
}
