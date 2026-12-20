use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Figure {
    pub source: String,
    /// Every adjacent pair is one declared edge. A single node has no edges.
    pub paths: Vec<Vec<String>>,
}
