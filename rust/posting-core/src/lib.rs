//! Deterministic, local replay of one warehouse's expense documents.
//! The supplied trace is only compared. It never supplies a starting balance.

pub mod application;
pub mod backup_impact;
pub mod bsl;
pub mod correction;
#[cfg(not(target_arch = "wasm32"))]
pub mod dap;
pub mod history;
pub mod ledger;
pub mod model;
pub mod print_form;
pub mod query;
pub mod register;
pub mod transfer;
pub mod trial;
#[cfg(target_arch = "wasm32")]
mod wasm;
pub mod workspace;

use model::{Report, Scenario};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;

pub const MAX_SCENARIO: usize = 256 * 1024;
pub const MAX_REPORT: usize = 1024 * 1024;
pub const MAX_OPERATION: usize = 16 * 1024;

fn decode<T: DeserializeOwned + Serialize>(raw: &[u8], limit: usize) -> Option<T> {
    if raw.len() > limit {
        return None;
    }
    // Direct deserialization catches duplicate fields. Serde also accepts positional
    // arrays for structs, so check the object representation independently.
    let typed: T = serde_json::from_slice(raw).ok()?;
    let value: Value = serde_json::from_slice(raw).ok()?;
    (serde_json::to_value(&typed).ok()? == value).then_some(typed)
}

pub fn replay(input: &[u8]) -> Result<Report, &'static str> {
    let scenario: Scenario = decode(input, MAX_SCENARIO).ok_or("INVALID_SCENARIO")?;
    let trace = ledger::run(&scenario)?;
    Ok(Report { scenario, trace })
}

/// Return a new, fully accepted history or an error. The caller owns the original.
pub fn correct(input: &[u8], change: &[u8]) -> Result<Report, &'static str> {
    let scenario: Scenario = decode(input, MAX_SCENARIO).ok_or("INVALID_SCENARIO")?;
    ledger::validate(&scenario)?;
    correction::calculate(&scenario, &correction::parse(change)?)
}

pub fn operation(input: &[u8]) -> Result<history::Operation, &'static str> {
    decode(input, MAX_OPERATION).ok_or("INVALID_OPERATION")
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Comparison {
    pub matched: bool,
    pub path: Option<String>,
}

// Walk only the trusted, fixed vocabulary. No values or keys from a foreign
// report are returned in diagnostics. Indices in the path start at zero.
fn first_difference(expected: &Value, actual: &Value, path: &str) -> Option<String> {
    match (expected, actual) {
        (Value::Object(a), Value::Object(b)) if a.len() == b.len() => {
            for (key, value) in a {
                let next = format!("{path}.{key}");
                let Some(found) = b.get(key) else {
                    return Some(next);
                };
                if let Some(diff) = first_difference(value, found, &next) {
                    return Some(diff);
                }
            }
            None
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => a
            .iter()
            .zip(b)
            .enumerate()
            .find_map(|(i, (a, b))| first_difference(a, b, &format!("{path}[{i}]"))),
        _ if expected == actual => None,
        _ => Some(path.to_owned()),
    }
}

/// Recompute the result from the separately supplied scenario. A match says
/// nothing about which program generated the report or where it ran.
pub fn compare(input: &[u8], observed: &[u8]) -> Result<Comparison, &'static str> {
    let expected = replay(input)?;
    let actual: Report = decode(observed, MAX_REPORT).ok_or("INVALID_REPORT")?;
    compare_reports(&expected, &actual)
}

fn compare_reports(expected: &Report, actual: &Report) -> Result<Comparison, &'static str> {
    if actual == expected {
        return Ok(Comparison {
            matched: true,
            path: None,
        });
    }
    let left = serde_json::to_value(expected).map_err(|_| "INVALID_SCENARIO")?;
    let right = serde_json::to_value(actual).map_err(|_| "INVALID_REPORT")?;
    Ok(Comparison {
        matched: false,
        path: first_difference(&left, &right, "$"),
    })
}
