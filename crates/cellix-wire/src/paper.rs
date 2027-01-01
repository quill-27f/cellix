//! What a LaTeX paper's page needs beside its text (1.107): what the project defines, how it
//! numbers and what its references say, read from all its files on the machine they're on. A
//! window that watches the document is sent it beside the text, and lays the page out itself.
//! Pictures, and the pieces only LaTeX can draw, come as `figures`.

use serde::{Deserialize, Serialize};

use crate::state::ObjectId;

pub const SINCE: u16 = 107;
/// What one paper's may come to, in bytes. Entries past it are left out: a page without one
/// shows its key.
pub const MOST_BYTES: usize = 512 << 10;

/// A command the paper defines.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Macro {
    pub name: String,
    pub arguments: u32,
    pub body: String,
}

/// A theorem-like environment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theorem {
    pub name: String,
    pub title: String,
    /// The counter it shares, usually its own.
    pub counter: String,
    pub numbered: bool,
}

/// Where numbering stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counters {
    pub algorithms: u32,
    /// Chapter, section, subsection and subsubsection.
    pub sections: [u32; 4],
    pub equations: u32,
    pub figures: u32,
    pub tables: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub theorems: Vec<(String, u32)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub appendix: bool,
}

/// All of it, sent again whole when any of it changes: it's read again only when the file is
/// saved.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paper {
    pub id: ObjectId,
    /// Numbering as this file starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Counters>,
    /// Numbering as each file it may take in ends, by its path from this file's folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<(String, Counters)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macros: Vec<Macro>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub theorems: Vec<Theorem>,
    /// What each label prints as.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<(String, String)>,
    /// What each citation key shows as: author and year.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub citations: Vec<(String, String)>,
    /// The keys it cites, in the order it first cites them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cited: Vec<String>,
    /// The `\\bibliographystyle`, which says how references are numbered.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub style: String,
    /// Each reference it cites as it reads: authors, year and title.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<(String, String)>,
}
