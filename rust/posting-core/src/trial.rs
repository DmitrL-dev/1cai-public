//! Try a different quantity on one rejected posting, without appending commands.
//! Preview takes only the scenario and the requested change. Export also
//! requires a full preview and independently recomputes it from that scenario.

use crate::model::{Command, Movement, Scenario};
use crate::{bsl, decode, ledger, register, MAX_OPERATION, MAX_REPORT};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const INVALID: &str = "INVALID_TRIAL";
const MISMATCH: &str = "TRIAL_MISMATCH";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Change {
    step: usize,
    line: usize,
    new_milli: i64,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Trial {
    pub schema: String,
    pub warehouse: String,
    pub scenario_sha256: String,
    pub trial_sha256: String,
    pub source_sha256: String,
    pub step: usize,
    pub line: usize,
    pub sku: String,
    pub old_milli: i64,
    pub new_milli: i64,
    pub available_milli: i64,
    pub requested_milli: i64,
    pub trial_requested_milli: i64,
    pub steps: Vec<Step>,
    pub balances: Vec<Balance>,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub step: usize,
    pub document: String,
    pub op: String,
    pub before: Outcome,
    pub after: Outcome,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub status: String,
    pub decision: usize,
    pub revision: u32,
    pub posted: bool,
    pub movements: Vec<Movement>,
    pub reverses_step: Option<usize>,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Balance {
    pub sku: String,
    pub before_milli: i64,
    pub after_milli: i64,
}

struct Replay {
    scenario: Scenario,
    source_sha256: String,
    outcomes: Vec<Outcome>,
    balances: Vec<register::Balance>,
}

fn checked_replay(inspected: bsl::Inspection, index: usize) -> Result<Replay, &'static str> {
    let report = inspected.report;
    let count = report.scenario.commands.len();
    if index >= count {
        return Err(INVALID);
    }
    if inspected.decisions.len() != count || ledger::run(&report.scenario)? != report.trace {
        return Err(MISMATCH);
    }
    // The register verifies the prefix too. Its opening is the stock just
    // before the selected step, and reversal links use absolute step numbers.
    let book = register::from_replay(&report, index, count).map_err(|_| MISMATCH)?;
    let mut outcomes: Vec<_> = report
        .trace
        .steps
        .into_iter()
        .zip(inspected.decisions)
        .map(|(step, decision)| Outcome {
            status: step.status,
            decision,
            revision: step.revision,
            posted: step.posted,
            movements: step.movements,
            reverses_step: None,
        })
        .collect();
    for movement in book.movements {
        outcomes[movement.step - 1].reverses_step = movement.reverses_step;
    }
    Ok(Replay {
        scenario: report.scenario,
        source_sha256: inspected.source.sha256,
        outcomes,
        balances: book.balances,
    })
}

fn requested(command: &Command, sku: &str) -> i64 {
    // At most 32 validated line quantities, including duplicate SKUs.
    command
        .lines
        .iter()
        .filter(|line| line.sku == sku)
        .map(|line| line.milli)
        .sum()
}

/// Recompute the entire history twice. Step and line numbers start at one.
/// A second refusal is a valid outcome and always includes the selected step.
pub fn preview(input: &[u8], change: &[u8]) -> Result<Trial, &'static str> {
    let change: Change = decode(change, MAX_OPERATION).ok_or(INVALID)?;
    calculate(input, change).map(|(trial, _)| trial)
}

/// Export only the exact, accepted alternative described by a full preview.
/// This binds both histories and the later reversals, even if the closing
/// balances happen to coincide. No request or journal ID is issued.
pub fn verified_copy(input: &[u8], observed: &[u8]) -> Result<String, &'static str> {
    let expected: Trial = decode(observed, MAX_REPORT).ok_or(INVALID)?;
    let change = Change {
        step: expected.step,
        line: expected.line,
        new_milli: expected.new_milli,
    };
    let (actual, text) = calculate(input, change)?;
    if actual != expected {
        return Err(MISMATCH);
    }
    if actual.steps.first().is_none_or(|s| s.after.status != "OK") {
        return Err("TRIAL_REFUSED");
    }
    Ok(text)
}

fn calculate(input: &[u8], change: Change) -> Result<(Trial, String), &'static str> {
    if !(1..=ledger::MAX_COMMANDS).contains(&change.step)
        || !ledger::valid_quantity_change(change.line, change.new_milli)
    {
        return Err(INVALID);
    }
    let index = change.step - 1;
    let before = checked_replay(bsl::inspect(input)?, index)?;
    if before.outcomes[index].status != "INSUFFICIENT_STOCK" {
        return Err("TRIAL_UNAVAILABLE");
    }

    // Only the private decoded copy is edited. Hash both typed encodings
    // in declaration order, independent of the input's layout or trailing LF.
    let mut scenario = before.scenario;
    let scenario_sha256 = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&scenario).map_err(|_| MISMATCH)?)
    );
    let command = &mut scenario.commands[index];
    let line = command.lines.get(change.line - 1).ok_or(INVALID)?;
    let old_milli = line.milli;
    if old_milli == change.new_milli {
        return Err(INVALID);
    }
    let sku = line.sku.clone();
    let requested_milli = requested(command, &sku);
    command.lines[change.line - 1].milli = change.new_milli;
    let trial_requested_milli = requested(command, &sku);
    let text = serde_json::to_string(&scenario).map_err(|_| MISMATCH)?;
    let after = checked_replay(bsl::inspect(text.as_bytes())?, index)?;
    if before.source_sha256 != after.source_sha256 || after.scenario != scenario {
        return Err(MISMATCH);
    }
    let available_milli = before
        .balances
        .iter()
        .find(|row| row.sku == sku)
        .ok_or(MISMATCH)?
        .opening_milli;
    let balances = before
        .balances
        .into_iter()
        .zip(after.balances)
        .map(|(old, new)| Balance {
            sku: old.sku,
            before_milli: old.closing_milli,
            after_milli: new.closing_milli,
        })
        .collect();
    // Intermediate balances are intentionally excluded from step equality.
    let steps = before
        .outcomes
        .into_iter()
        .zip(after.outcomes)
        .enumerate()
        .skip(index)
        .filter(|(i, (old, new))| *i == index || old != new)
        .map(|(i, (before, after))| Step {
            step: i + 1,
            document: scenario.commands[i].document.clone(),
            op: scenario.commands[i].op.clone(),
            before,
            after,
        })
        .collect();
    let trial = Trial {
        schema: "rentgen.expense.trial/1".into(),
        warehouse: scenario.warehouse,
        scenario_sha256,
        trial_sha256: format!("{:x}", Sha256::digest(text.as_bytes())),
        source_sha256: before.source_sha256,
        step: change.step,
        line: change.line,
        sku,
        old_milli,
        new_milli: change.new_milli,
        available_milli,
        requested_milli,
        trial_requested_milli,
        steps,
        balances,
    };
    if serde_json::to_vec(&trial).map_err(|_| MISMATCH)?.len() > MAX_REPORT {
        return Err("OUTPUT_TOO_LARGE");
    }
    Ok((trial, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: &[u8] = include_bytes!("../fixtures/expense.json");

    #[test]
    fn a_disputed_rejection_outside_the_selected_window_invalidates_the_trial() {
        let mut inspected = bsl::inspect(INPUT).unwrap();
        // Changing one refusal into another preserves stock and register totals.
        inspected.report.trace.steps[1].status = "NOT_POSTED".into();
        assert!(matches!(checked_replay(inspected, 5), Err(MISMATCH)));
    }

    #[test]
    fn deep_arrays_are_rejected_even_within_the_byte_limits() {
        let nested = format!("{}1{}", "[".repeat(2048), "]".repeat(2048));
        let change = format!(r#"{{"step":6,"line":{nested},"new_milli":1}}"#);
        assert!(change.len() < MAX_OPERATION);
        assert_eq!(preview(INPUT, change.as_bytes()), Err(INVALID));
        assert_eq!(
            preview(nested.as_bytes(), br#"{"step":6,"line":3,"new_milli":1}"#),
            Err("INVALID_SCENARIO")
        );
    }
}
