//! Replace an active posting by replaying a cancellation and a new posting.
//! Only a complete, independently checked pair leaves the private scenario.

use crate::model::{Command, Line, Report, Scenario, Trace};
use crate::{application, decode, ledger, MAX_OPERATION};
use serde::{Deserialize, Serialize};

const INVALID: &str = "INVALID_CORRECTION";

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Correction {
    pub warehouse: String,
    pub document: String,
    pub expected_revision: u32,
    pub lines: Vec<Line>,
}

impl Correction {
    // Check the supplied revision as-is, even when it is the last legal value.
    // The revision for the actual post comes from the accepted cancellation.
    fn validated_post(&self) -> Result<Command, &'static str> {
        if !ledger::valid_code(&self.warehouse) {
            return Err(INVALID);
        }
        let post = Command {
            op: ledger::POST.into(),
            document: self.document.clone(),
            expected_revision: self.expected_revision,
            lines: self.lines.clone(),
        };
        ledger::validate_command(&post).map_err(|_| INVALID)?;
        Ok(post)
    }
}

pub fn parse(input: &[u8]) -> Result<Correction, &'static str> {
    let change: Correction = decode(input, MAX_OPERATION).ok_or(INVALID)?;
    change.validated_post()?;
    Ok(change)
}

// Business rejections are normal steps in a replay. For a correction either
// rejection aborts the pair, while rejections in the original prefix stay put.
fn accepted_revision(trace: &Trace) -> Result<u32, &'static str> {
    let step = trace.steps.last().ok_or("INVALID_SCENARIO")?;
    match step.status.as_str() {
        "OK" => Ok(step.revision),
        "STALE_REVISION" => Err("STALE_REVISION"),
        "NOT_POSTED" => Err("NOT_POSTED"),
        "UNKNOWN_SKU" => Err("UNKNOWN_SKU"),
        "INSUFFICIENT_STOCK" => Err("INSUFFICIENT_STOCK"),
        _ => Err("INVALID_SCENARIO"),
    }
}

/// Return the original history plus two accepted commands, or just the error.
pub fn calculate(scenario: &Scenario, change: &Correction) -> Result<Report, &'static str> {
    ledger::validate(scenario)?;
    let mut post = change.validated_post()?;
    if scenario.warehouse != change.warehouse {
        return Err("WAREHOUSE_MISMATCH");
    }
    if scenario.commands.len() + 2 > ledger::MAX_COMMANDS {
        return Err("HISTORY_FULL");
    }

    let mut scenario = scenario.clone();
    scenario.commands.push(Command {
        op: ledger::CANCEL.into(),
        document: change.document.clone(),
        expected_revision: change.expected_revision,
        lines: Vec::new(),
    });
    post.expected_revision = accepted_revision(&ledger::run(&scenario)?)?;
    scenario.commands.push(post);
    let trace = ledger::run(&scenario)?;
    accepted_revision(&trace)?;

    // Attestation compares the entire replay with BSL and checks the register
    // from the opening balances through the replacement posting.
    let input = serde_json::to_vec(&scenario).map_err(|_| "INVALID_SCENARIO")?;
    application::attest(&input)?;
    Ok(Report { scenario, trace })
}
