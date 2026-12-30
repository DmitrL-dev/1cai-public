//! A printable snapshot of one posting still in force at the end of a replay.
use crate::model::{Line, Step};
use crate::{ledger, register, replay};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const MISMATCH: &str = "REGISTER_MISMATCH";

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct PrintForm {
    pub schema: String,
    pub warehouse: String,
    pub document: String,
    pub revision: u32,
    pub issued_at: usize,
    pub verified_through: usize,
    pub scenario_sha256: String,
    /// Original quantities in thousandths, preserving order and repeated SKUs.
    pub lines: Vec<Line>,
    /// One positive issued quantity per SKU in ascending code order.
    pub totals: Vec<Line>,
}

fn checked_totals(
    lines: &[Line],
    posted: &Step,
    issued_at: usize,
    movements: Vec<register::Movement>,
) -> Result<Vec<Line>, &'static str> {
    // At most 32 validated lines of 999_999_999_999 thousandths fit in i64.
    let mut remaining = BTreeMap::<&str, i64>::new();
    for line in lines {
        *remaining.entry(&line.sku).or_default() += line.milli;
    }
    let mut totals = Vec::with_capacity(remaining.len());
    for row in movements.into_iter().filter(|row| row.step == issued_at) {
        let milli = remaining.remove(row.sku.as_str()).ok_or(MISMATCH)?;
        if row.document != posted.document
            || row.revision != posted.revision
            || row.op != ledger::POST
            || row.reverses_step.is_some()
            || row.delta_milli != -milli
        {
            return Err(MISMATCH);
        }
        totals.push(Line {
            sku: row.sku,
            milli,
        });
    }
    if totals.is_empty() || !remaining.is_empty() {
        return Err(MISMATCH);
    }
    totals.sort_unstable_by(|a, b| a.sku.cmp(&b.sku));
    Ok(totals)
}

/// Select a one-based command in the complete scenario supplied by the caller.
/// Use the verified scenario bytes, and discard the form if that snapshot changes.
pub fn issue(input: &[u8], step: usize) -> Result<PrintForm, &'static str> {
    let report = replay(input)?;
    let scenario = report.scenario;
    let index = step.checked_sub(1).ok_or("INVALID_STEP")?;
    let command = scenario.commands.get(index).ok_or("INVALID_STEP")?;
    let posted = report.trace.steps.get(index).ok_or(MISMATCH)?;
    // A rejected repost can still describe a previously posted document.
    if command.op != ledger::POST || posted.status != "OK" {
        return Err("NOT_POSTED");
    }

    let verified_through = scenario.commands.len();
    let stock = register::query(input, index, verified_through)?;
    let latest = report
        .trace
        .steps
        .iter()
        .rfind(|item| item.document == command.document)
        .ok_or(MISMATCH)?;
    // A repost of the same document has a new revision. The register links
    // its earlier cancellation to the exact issuing step, even across retries.
    let current = latest.posted && latest.revision == posted.revision;
    let reversed = stock
        .movements
        .iter()
        .any(|m| m.reverses_step == Some(step));
    match (current, reversed) {
        (true, false) => {}
        (false, true) => return Err("POSTING_REVERSED"),
        _ => return Err(MISMATCH),
    }
    let totals = checked_totals(&command.lines, posted, step, stock.movements)?;
    // Same typed field order and no trailing LF, as in application::attest.
    let canonical = serde_json::to_vec(&scenario).map_err(|_| "INVALID_SCENARIO")?;
    Ok(PrintForm {
        schema: "rentgen.expense.print-form/1".into(),
        warehouse: scenario.warehouse,
        document: command.document.clone(),
        revision: posted.revision,
        issued_at: step,
        verified_through,
        scenario_sha256: format!("{:x}", Sha256::digest(canonical)),
        lines: command.lines.clone(),
        totals,
    })
}

#[cfg(test)]
#[test]
fn every_printed_total_needs_one_matching_movement_of_its_own_revision() {
    let input = include_bytes!("../fixtures/expense.json");
    let report = replay(input).unwrap();
    let lines = &report.scenario.commands[8].lines;
    let post = &report.trace.steps[8];
    let verify = |rows| checked_totals(lines, post, 9, rows);
    let mut rows = register::query(input, 8, 9).unwrap().movements;
    assert!(verify(rows.clone()).is_ok());
    let mut damaged = rows.clone();
    damaged[0].delta_milli -= 1;
    assert_eq!(verify(damaged), Err(MISMATCH));
    let mut stale = rows.clone();
    stale[0].revision = 1;
    assert_eq!(verify(stale), Err(MISMATCH));
    let last = rows.pop().unwrap();
    assert_eq!(verify(rows.clone()), Err(MISMATCH));
    rows.extend([last.clone(), last]);
    assert_eq!(verify(rows), Err(MISMATCH));
}
