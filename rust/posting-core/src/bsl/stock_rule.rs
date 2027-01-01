//! Compare the bundled BSL stock guard with a one-character edit in memory.
//! No source, expression, balance or previous result can be supplied by the caller.
mod path;
mod step;
pub use path::{compare_path, Condition, PathComparison, Transition};
pub use step::{compare_step, StepComparison, StepExecution, StockCheck};

use super::{debugger, evaluate, inspect, ledger, Inspection, Source, INVALID, MODULE, OUTPUT};
use crate::model::{Report, Step};
use crate::register::{self, Register};
use crate::MAX_REPORT;
use serde::Serialize;
use sha2::{Digest, Sha256};

const ORIGINAL: &str = "Если Пара.Значение > Остатки[Пара.Ключ] Тогда";
const EDITED: &str = "Если Пара.Значение >= Остатки[Пара.Ключ] Тогда";

#[derive(Debug, Serialize)]
pub struct Comparison {
    pub schema: &'static str,
    pub scenario_sha256: String,
    pub source_sha256: String,
    pub edited_sha256: String,
    pub line: usize,
    pub original: &'static str,
    pub edited: &'static str,
    pub steps: usize,
    pub status_changes: Vec<usize>,
    pub movement_changes: Vec<usize>,
    pub balance_changes: Vec<usize>,
    pub first: Option<Divergence>,
}

#[derive(Debug, Serialize)]
pub struct Divergence {
    pub step: usize,
    pub sku: String,
    pub requested_milli: i64,
    pub available_milli: i64,
    pub original_decision: usize,
    pub edited_decision: usize,
    pub original: Step,
    pub edited: Step,
}

/// Turnovers are reconstructed independently for the two BSL executions.
/// Both registers cover the complete scenario and use absolute step numbers.
#[derive(Debug, Serialize)]
pub struct RegisterComparison {
    pub schema: &'static str,
    pub rule: Comparison,
    pub original: Register,
    pub edited: Register,
    pub reversal_changes: Vec<ReversalChange>,
}

/// A missing origin means that the cancellation did not take effect on that side.
#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct ReversalChange {
    pub step: usize,
    pub document: String,
    pub original: Option<usize>,
    pub edited: Option<usize>,
}

fn guard_line(source: &Source, statement: &str) -> Result<usize, &'static str> {
    let mut hits = source
        .text
        .lines()
        .enumerate()
        .filter(|(_, s)| s.trim() == statement);
    let (index, _) = hits.next().ok_or(INVALID)?;
    if hits.next().is_some() {
        return Err(INVALID);
    }
    Ok(source.first_line + index)
}

// The first different outcome shares the same starting balances in both runs.
// Read the actual pair from the last guard visited before the changed return.
// This also handles repeated SKUs and more than one exact depletion in a step.
fn divergence(
    module: &str,
    line: usize,
    index: usize,
    original: &Inspection,
    edited: &Inspection,
) -> Result<Divergence, &'static str> {
    let step = index + 1;
    let before = &original.report.trace.steps[index];
    let after = &edited.report.trace.steps[index];
    let scenario = &original.report.scenario;
    let previous = if index == 0 {
        &scenario.opening
    } else {
        &original.report.trace.steps[index - 1].balances
    };
    if before.status != "OK"
        || after.status != "INSUFFICIENT_STOCK"
        || before.op != ledger::POST
        || !before.posted
        || after.posted
        || before.document != after.document
        || before.op != after.op
        || !after.movements.is_empty()
        || &after.balances != previous
    {
        return Err(OUTPUT);
    }
    let recording = debugger::record(module, scenario.clone(), step)?;
    if recording.source.sha256 != edited.source.sha256
        || recording.decision != edited.decisions[index]
    {
        return Err(OUTPUT);
    }
    let event = recording
        .events
        .iter()
        .rev()
        .find(|event| event.line == line)
        .ok_or(OUTPUT)?;
    let StockCheck {
        sku,
        requested_milli,
        available_milli,
    } = step::guard_values(event)?;
    if requested_milli != available_milli
        || requested_milli <= 0
        || !previous
            .iter()
            .any(|b| b.sku == sku && b.milli == available_milli)
        || !before
            .movements
            .iter()
            .any(|m| m.sku == sku && m.delta_milli == -requested_milli)
        || !before.balances.iter().any(|b| b.sku == sku && b.milli == 0)
    {
        return Err(OUTPUT);
    }
    Ok(Divergence {
        step,
        sku,
        requested_milli,
        available_milli,
        original_decision: original.decisions[index],
        edited_decision: recording.decision,
        original: before.clone(),
        edited: after.clone(),
    })
}

/// Replay both versions from the same opening stock. The ledger is an
/// independent check on the unedited run, never an input to either BSL run.
pub fn compare(input: &[u8]) -> Result<Comparison, &'static str> {
    replays(input).map(|(comparison, _, _)| comparison)
}

fn edited_module() -> Result<String, &'static str> {
    if MODULE.matches(ORIGINAL).count() != 1 {
        return Err(INVALID);
    }
    Ok(MODULE.replacen(ORIGINAL, EDITED, 1))
}

fn replays(input: &[u8]) -> Result<(Comparison, Report, Report), &'static str> {
    let original = inspect(input)?;
    let scenario = &original.report.scenario;
    if ledger::run(scenario)? != original.report.trace {
        return Err(OUTPUT);
    }
    let line = guard_line(&original.source, ORIGINAL)?;
    let module = edited_module()?;
    let edited = evaluate(&module, scenario.clone())?;
    if guard_line(&edited.source, EDITED)? != line || edited.source.sha256 == original.source.sha256
    {
        return Err(INVALID);
    }
    let mut status_changes = Vec::new();
    let mut movement_changes = Vec::new();
    let mut balance_changes = Vec::new();
    let mut first = None;
    for (index, (a, b)) in original
        .report
        .trace
        .steps
        .iter()
        .zip(&edited.report.trace.steps)
        .enumerate()
    {
        if a.status != b.status {
            status_changes.push(index + 1);
        }
        if a.movements != b.movements {
            movement_changes.push(index + 1);
        }
        if a.balances != b.balances {
            balance_changes.push(index + 1);
        }
        if first.is_none() && a != b {
            first = Some(divergence(&module, line, index, &original, &edited)?);
        }
    }
    let digest = Sha256::digest(serde_json::to_vec(scenario).map_err(|_| OUTPUT)?);
    let comparison = Comparison {
        schema: "rentgen.expense.stock-rule/1",
        scenario_sha256: format!("{digest:x}"),
        source_sha256: original.source.sha256,
        edited_sha256: edited.source.sha256,
        line,
        original: ORIGINAL,
        edited: EDITED,
        steps: scenario.commands.len(),
        status_changes,
        movement_changes,
        balance_changes,
        first,
    };
    Ok((comparison, original.report, edited.report))
}

// Every movement of an accepted cancellation refers to the same posting.
// A document can have several items, so report each changed origin only once.
fn reversal_links(book: &Register) -> Vec<Option<usize>> {
    let mut links = vec![None; book.through];
    for row in &book.movements {
        if let Some(origin) = row.reverses_step {
            links[row.step - 1] = Some(origin);
        }
    }
    links
}

/// Reconcile each run against its own movements. The edited BSL rule can
/// legitimately refuse a posting which the unmodified ledger accepts.
pub fn compare_register(input: &[u8]) -> Result<RegisterComparison, &'static str> {
    let (rule, left, right) = replays(input)?;
    let original = register::from_replay(&left, 0, rule.steps)?;
    let edited = register::from_replay(&right, 0, rule.steps)?;
    let a = reversal_links(&original);
    let b = reversal_links(&edited);
    let mut reversal_changes = Vec::new();
    for (index, command) in left.scenario.commands.iter().enumerate() {
        if a[index] != b[index] {
            reversal_changes.push(ReversalChange {
                step: index + 1,
                document: command.document.clone(),
                original: a[index],
                edited: b[index],
            });
        }
    }
    let comparison = RegisterComparison {
        schema: "rentgen.expense.stock-register/1",
        rule,
        original,
        edited,
        reversal_changes,
    };
    if serde_json::to_vec(&comparison).map_err(|_| OUTPUT)?.len() > MAX_REPORT {
        return Err("OUTPUT_TOO_LARGE");
    }
    Ok(comparison)
}
