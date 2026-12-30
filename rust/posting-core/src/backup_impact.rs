//! Recompute what an earlier boundary would omit from a warehouse scenario.
//! The scenario has no request IDs. Only the journal CLI checks the actual
//! backup bytes, their trusted digests and the shared request prefix.
use crate::{decode, ledger::MAX_COMMANDS, model::Report, register, replay, MAX_REPORT};
use serde::{Deserialize, Serialize};

const SCHEMA: &str = "rentgen.expense.backup-comparison/1";
const INVALID: &str = "INVALID_COMPARISON";
const MISMATCH: &str = "COMPARISON_MISMATCH";

// Declaration order is the byte-level contract of journal compare-backups.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    pub schema: String,
    pub warehouse: String,
    pub base_sha256: String,
    pub current_sha256: String,
    pub base_entries: usize,
    pub current_entries: usize,
    pub status: String,
    pub missing: Vec<Missing>,
    pub register: Option<register::Register>,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Missing {
    pub step: usize,
    pub document: String,
    pub op: String,
    pub revision: u32,
    pub status: String,
    pub posted: bool,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Preview {
    pub warehouse: String,
    pub base_entries: usize,
    pub current_entries: usize,
    pub status: String,
    pub missing: Vec<Missing>,
    pub register: Option<register::Register>,
}

fn bounded<T: Serialize>(value: T) -> Result<T, &'static str> {
    if serde_json::to_vec(&value).map_err(|_| INVALID)?.len() > MAX_REPORT {
        return Err("OUTPUT_TOO_LARGE");
    }
    Ok(value)
}

fn from_replay(report: Report, after: usize) -> Result<Preview, &'static str> {
    let through = report.scenario.commands.len();
    let (status, register) = if after == through {
        ("identical", None)
    } else {
        // The register checks the range and visits the prefix too. A reversal
        // in the omitted suffix may refer to a posting before the boundary.
        (
            "extended",
            Some(register::from_replay(&report, after, through)?),
        )
    };
    let missing = report
        .trace
        .steps
        .into_iter()
        .enumerate()
        .skip(after)
        .map(|(index, step)| Missing {
            step: index + 1,
            document: step.document,
            op: step.op,
            revision: step.revision,
            status: step.status,
            posted: step.posted,
        })
        .collect();
    Ok(Preview {
        warehouse: report.scenario.warehouse,
        base_entries: after,
        current_entries: through,
        status: status.into(),
        missing,
        register,
    })
}

/// Preview the suffix after an absolute step, without claiming any backup exists.
pub fn preview(scenario: &[u8], after: usize) -> Result<Preview, &'static str> {
    bounded(from_replay(replay(scenario)?, after)?)
}

fn valid_pin(pin: &str) -> bool {
    pin.len() == 64 && pin.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Preview {
    /// Attach caller-supplied backup digests. This checks their representation
    /// and consistency with the boundary, never the external files.
    pub fn with_pins(self, base: &str, current: &str) -> Result<Comparison, &'static str> {
        if !valid_pin(base) || !valid_pin(current) {
            return Err(INVALID);
        }
        if (base == current) != (self.base_entries == self.current_entries) {
            return Err(MISMATCH);
        }
        bounded(Comparison {
            schema: SCHEMA.into(),
            warehouse: self.warehouse,
            base_sha256: base.into(),
            current_sha256: current.into(),
            base_entries: self.base_entries,
            current_entries: self.current_entries,
            status: self.status,
            missing: self.missing,
            register: self.register,
        })
    }
}

/// Check the entire comparison against a fresh replay of the current scenario.
/// The shared decoder also requires explicit nulls for absent optional values.
pub fn verify(scenario: &[u8], input: &[u8]) -> Result<Comparison, &'static str> {
    let report = replay(scenario)?;
    let supplied: Comparison = decode(input, MAX_REPORT).ok_or(INVALID)?;
    if supplied.schema != SCHEMA
        || supplied.base_entries > supplied.current_entries
        || supplied.current_entries > MAX_COMMANDS
        || supplied.missing.len() > MAX_COMMANDS
    {
        return Err(INVALID);
    }
    if supplied.current_entries != report.scenario.commands.len() {
        return Err(MISMATCH);
    }
    let expected = from_replay(report, supplied.base_entries)?
        .with_pins(&supplied.base_sha256, &supplied.current_sha256)?;
    if supplied != expected {
        return Err(MISMATCH);
    }
    Ok(expected)
}
