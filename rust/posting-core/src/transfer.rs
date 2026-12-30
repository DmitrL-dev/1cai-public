//! Check an independent observation before preparing an owner-only journal.
//! A persisted plan is a comparison target. Always rebuild it from both inputs.

use crate::history::{History, Operation, Receipt};
use crate::model::Report;
use crate::{application, decode, ledger, register, replay, MAX_REPORT, MAX_SCENARIO};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt;

type Result<T> = std::result::Result<T, &'static str>;
const MISMATCH: &str = "TRANSFER_MISMATCH";
const CONFLICT: &str = "TRANSFER_CONFLICT";

#[derive(Eq, PartialEq, Serialize)]
pub struct Plan {
    schema: &'static str,
    run_id: String,
    scenario_file_sha256: String,
    report_file_sha256: String,
    warehouse: String,
    steps: usize,
    rejected: usize,
    products: usize,
    documents: usize,
    movements: usize,
    reversals: Vec<[usize; 2]>,
    attestation: application::Receipt,
    history_sha256: String,
    // Replay every request once when preparing the plan. Checkpoints can
    // then copy verified entries without reapplying every earlier request.
    #[serde(skip_serializing)]
    history: History,
}

impl fmt::Debug for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plan")
            .field("steps", &self.steps)
            .field("history_sha256", &self.history_sha256)
            .finish_non_exhaustive()
    }
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn encode(value: &impl Serialize) -> Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|_| "TRANSFER_ENCODING_FAILED")
}

fn request_id(run_id: &str, position: usize) -> String {
    format!("MIG-{run_id}-{position:02}")
}

fn checked_history(report: &Report, run_id: &str) -> Result<History> {
    let mut initial = report.scenario.clone();
    initial.commands.clear();
    let mut history = History::new(initial)?;
    for (index, command) in report.scenario.commands.iter().enumerate() {
        let position = index + 1;
        let expected = Receipt {
            schema: "rentgen.expense.receipt/1".into(),
            request_id: request_id(run_id, position),
            position,
            step: report.trace.steps.get(index).ok_or(MISMATCH)?.clone(),
        };
        let (receipt, appended) = history.apply(Operation {
            warehouse: report.scenario.warehouse.clone(),
            request_id: expected.request_id.clone(),
            command: command.clone(),
        })?;
        // A business rejection occupies its own position and must replay
        // with the same status, revision, movements and entire stock snapshot.
        if !appended || receipt != expected {
            return Err(MISMATCH);
        }
    }
    if history.report()? != *report {
        return Err(MISMATCH);
    }
    Ok(history)
}

/// The observed report is never used to initialize balances or issue commands.
pub fn plan(input: &[u8], observed: &[u8], run_id: &str) -> Result<Plan> {
    if run_id.len() > 20 || !ledger::valid_code(run_id) {
        return Err("INVALID_RUN_ID");
    }
    let report = replay(input)?;
    if decode::<Report>(observed, MAX_REPORT).ok_or("INVALID_REPORT")? != report {
        return Err(MISMATCH);
    }
    let attestation = application::attest(input)?;
    let commands = &report.scenario.commands;
    let register = register::query(input, 0, commands.len())?;
    // A multi-product cancellation has many movements but one original posting.
    let reversals: BTreeSet<_> = register
        .movements
        .iter()
        .filter_map(|item| item.reverses_step.map(|origin| [item.step, origin]))
        .collect();
    if reversals.len() != register.cancelled {
        return Err(MISMATCH);
    }
    let history = checked_history(&report, run_id)?;
    Ok(Plan {
        schema: "rentgen.expense.transfer/1",
        run_id: run_id.into(),
        scenario_file_sha256: sha256(input),
        report_file_sha256: sha256(observed),
        warehouse: register.warehouse,
        steps: commands.len(),
        rejected: register.rejected,
        products: register.opening_count,
        documents: commands
            .iter()
            .map(|cmd| cmd.document.as_str())
            .collect::<BTreeSet<_>>()
            .len(),
        movements: register.movements.len(),
        reversals: reversals.into_iter().collect(),
        attestation,
        history_sha256: sha256(&encode(&history)?),
        history,
    })
}

impl Plan {
    /// Digest of the exact CLI output, including its single trailing LF.
    pub fn digest(&self) -> Result<String> {
        let mut bytes = encode(self)?;
        bytes.push(b'\n');
        Ok(sha256(&bytes))
    }

    pub fn steps(&self) -> usize {
        self.steps
    }

    pub fn key(&self, position: usize) -> Result<String> {
        if !(1..=self.steps).contains(&position) {
            return Err("INVALID_STEP");
        }
        Ok(request_id(&self.run_id, position))
    }

    fn check_input(&self, input: &[u8]) -> Result<()> {
        if input.len() > MAX_SCENARIO || sha256(input) != self.scenario_file_sha256 {
            return Err(MISMATCH);
        }
        Ok(())
    }

    /// Zero selects only the opening inventory. Every entry was accepted via
    /// History::apply in owner scope, so all prefixes use the initial schema.
    pub fn prefix(&self, input: &[u8], through: usize) -> Result<History> {
        self.check_input(input)?;
        let entries = self.history.entries.get(..through).ok_or("INVALID_STEP")?;
        Ok(History {
            schema: self.history.schema.clone(),
            initial: self.history.initial.clone(),
            entries: entries.to_vec(),
        })
    }

    /// Check the plan digest separately: two transfers may share a prefix,
    /// especially before the first request has been written.
    pub fn verify_prefix(&self, input: &[u8], saved: &History) -> Result<usize> {
        self.check_input(input)?;
        if saved.schema != self.history.schema
            || saved.initial != self.history.initial
            || !self.history.entries.starts_with(&saved.entries)
        {
            return Err(CONFLICT);
        }
        Ok(saved.entries.len())
    }
}
