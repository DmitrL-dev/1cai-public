//! The wire format is shared by the command line, the offline form and the BSL adapter.
//! All quantities use integral thousandths. No dates, locale settings or wall clock
//! are implicit inputs of a replay.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub schema: String,
    pub warehouse: String,
    pub opening: Vec<Balance>,
    pub commands: Vec<Command>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Balance {
    pub sku: String,
    pub milli: i64,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub sku: String,
    pub milli: i64,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub op: String,
    pub document: String,
    pub expected_revision: u32,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    pub schema: String,
    pub warehouse: String,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub document: String,
    pub op: String,
    pub revision: u32,
    pub posted: bool,
    pub status: String,
    pub movements: Vec<Movement>,
    pub balances: Vec<Balance>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Movement {
    pub sku: String,
    pub delta_milli: i64,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub scenario: Scenario,
    pub trace: Trace,
}
