//! Remote document reads. Only the requesting window sees the choice and completion.
use crate::state::ObjectId;
use serde::{Deserialize, Serialize};

pub const SINCE: u16 = 80;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Docs {
    pub tabs: Vec<Doc>,
    pub read: Option<Read>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doc {
    pub id: ObjectId,
    pub version: String,
    pub synced: u64,
    pub server: String,
    pub others: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {
    pub serial: u64,
    pub stage: Stage,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    Pick(Vec<String>),
    Reading,
    Done {
        open: Option<String>,
        notice: String,
    },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    Read(String),
    Through { request: u64, server: String },
    Sync(ObjectId),
    Browser(ObjectId),
    Choose,
}
