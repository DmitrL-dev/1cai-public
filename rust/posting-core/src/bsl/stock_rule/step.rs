//! Explain a single command in the two executions of a trial. No trace or
//! balance supplied by a client is ever used to select the active document.
use super::{
    debugger, edited_module, guard_line, ledger, register, reversal_links, EDITED, INVALID, MODULE,
    ORIGINAL, OUTPUT,
};
use crate::bsl::{DebugEvent, DebugReport};
use crate::model::{Report, Scenario, Step};
use crate::{decode, MAX_REPORT, MAX_SCENARIO};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Debug, Serialize)]
pub struct StepComparison {
    pub schema: &'static str,
    pub scenario_sha256: String,
    pub step: usize,
    pub line: usize,
    pub expected_revision: u32,
    pub original: StepExecution,
    pub edited: StepExecution,
}

#[derive(Debug, Serialize)]
pub struct StepExecution {
    pub source_sha256: String,
    pub revision_before: u32,
    pub posted_before: bool,
    /// In interpreter order. A return before the loop leaves this empty.
    pub checks: Vec<StockCheck>,
    pub decision: usize,
    pub result: Step,
    pub reverses_step: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct StockCheck {
    pub sku: String,
    pub requested_milli: i64,
    pub available_milli: i64,
}

pub(super) fn guard_values(event: &DebugEvent) -> Result<StockCheck, &'static str> {
    let sku = event
        .locals
        .get("Пара.Ключ")
        .and_then(|s| s.as_str())
        .ok_or(OUTPUT)?;
    let amount = |key: &str| event.locals.get(key).and_then(|v| v.as_i64()).ok_or(OUTPUT);
    Ok(StockCheck {
        sku: sku.to_owned(),
        requested_milli: amount("Пара.Значение")?,
        available_milli: amount("Остатки[Пара.Ключ]")?,
    })
}

fn execution(
    recording: &DebugReport,
    report: &Report,
    line: usize,
) -> Result<StepExecution, &'static str> {
    let index = recording.step - 1;
    let state = &recording.events.first().ok_or(OUTPUT)?.locals;
    let revision_before = state
        .get("Состояние.Ревизия")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(OUTPUT)?;
    let posted_before = state
        .get("Состояние.Проведен")
        .and_then(|v| v.as_bool())
        .ok_or(OUTPUT)?;
    let result = &report.trace.steps[index];
    let prior = report.trace.steps[..index]
        .iter()
        .rev()
        .find(|row| row.document == result.document);
    if prior.map_or((0, false), |row| (row.revision, row.posted))
        != (revision_before, posted_before)
    {
        return Err(OUTPUT);
    }
    let checks = recording
        .events
        .iter()
        .filter(|event| event.line == line)
        .map(guard_values)
        .collect::<Result<Vec<_>, _>>()?;
    let book = register::from_replay(report, 0, report.trace.steps.len())?;
    Ok(StepExecution {
        source_sha256: recording.source.sha256.clone(),
        revision_before,
        posted_before,
        checks,
        decision: recording.decision,
        result: result.clone(),
        reverses_step: reversal_links(&book)[index],
    })
}

/// Select by absolute command number. Each recording and its register come
/// from one evaluation, even for a refusal that leaves all balances unchanged.
pub fn compare_step(input: &[u8], step: usize) -> Result<StepComparison, &'static str> {
    recordings(input, step).map(|(comparison, _, _)| comparison)
}

pub(super) fn recordings(
    input: &[u8],
    step: usize,
) -> Result<(StepComparison, DebugReport, DebugReport), &'static str> {
    let scenario: Scenario = decode(input, MAX_SCENARIO).ok_or("INVALID_SCENARIO")?;
    let (original, left) = debugger::record_with_report(MODULE, scenario, step)?;
    let scenario = &left.scenario;
    if ledger::run(scenario)? != left.trace {
        return Err(OUTPUT);
    }
    let line = guard_line(&original.source, ORIGINAL)?;
    let (edited, right) = debugger::record_with_report(&edited_module()?, scenario.clone(), step)?;
    if guard_line(&edited.source, EDITED)? != line || original.source.sha256 == edited.source.sha256
    {
        return Err(INVALID);
    }
    let digest = Sha256::digest(serde_json::to_vec(scenario).map_err(|_| OUTPUT)?);
    let comparison = StepComparison {
        schema: "rentgen.expense.stock-step/1",
        scenario_sha256: format!("{digest:x}"),
        step,
        line,
        expected_revision: scenario.commands[step - 1].expected_revision,
        original: execution(&original, &left, line)?,
        edited: execution(&edited, &right, line)?,
    };
    if serde_json::to_vec(&comparison).map_err(|_| OUTPUT)?.len() > MAX_REPORT {
        return Err("OUTPUT_TOO_LARGE");
    }
    Ok((comparison, original, edited))
}
