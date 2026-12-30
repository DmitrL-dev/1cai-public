//! Warehouse turnover between two positions of a freshly replayed scenario.
use crate::model::{Command, Report, Step};
use crate::{replay, MAX_REPORT};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) const SCHEMA: &str = "rentgen.expense.register/1";
const MISMATCH: &str = "REGISTER_MISMATCH";

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Register {
    pub schema: String,
    pub warehouse: String,
    pub after: usize,
    pub through: usize,
    pub opening_count: usize,
    pub posted: usize,
    pub cancelled: usize,
    pub rejected: usize,
    pub balances: Vec<Balance>,
    pub movements: Vec<Movement>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Balance {
    pub sku: String,
    pub opening_milli: i64,
    pub issued_milli: i64,
    pub returned_milli: i64,
    pub closing_milli: i64,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Movement {
    pub step: usize,
    pub document: String,
    pub revision: u32,
    pub op: String,
    pub sku: String,
    pub delta_milli: i64,
    pub reverses_step: Option<usize>,
}

#[derive(Default)]
struct Document<'a> {
    revision: u32,
    active: Option<(usize, &'a Command)>,
}

impl<'a> Document<'a> {
    // The original lines, including duplicates, must account for every movement
    // on both posting and cancellation. Rejections leave the active link intact.
    fn verify(
        &mut self,
        number: usize,
        cmd: &'a Command,
        step: &Step,
    ) -> Result<Option<usize>, &'static str> {
        if cmd.document != step.document || cmd.op != step.op {
            return Err(MISMATCH);
        }
        let mut reverses = None;
        if step.status == "OK" {
            if cmd.expected_revision != self.revision {
                return Err(MISMATCH);
            }
            let issued = match cmd.op.as_str() {
                "post" if self.active.is_none() => {
                    self.active = Some((number, cmd));
                    cmd
                }
                "cancel" => {
                    let (origin, posted) = self.active.take().ok_or(MISMATCH)?;
                    reverses = Some(origin);
                    posted
                }
                _ => return Err(MISMATCH),
            };
            let mut expected = BTreeMap::<&str, i64>::new();
            // Validated bounds: even 64 x 32 x 999_999_999_999 fits in i64.
            for line in &issued.lines {
                let delta = if reverses.is_some() {
                    line.milli
                } else {
                    -line.milli
                };
                *expected.entry(line.sku.as_str()).or_default() += delta;
            }
            for movement in &step.movements {
                if expected.remove(movement.sku.as_str()) != Some(movement.delta_milli) {
                    return Err(MISMATCH);
                }
            }
            if !expected.is_empty() {
                return Err(MISMATCH);
            }
            self.revision += 1;
        } else if !step.movements.is_empty() {
            return Err(MISMATCH);
        }
        if step.revision != self.revision || step.posted != self.active.is_some() {
            return Err(MISMATCH);
        }
        Ok(reverses)
    }
}

impl Register {
    fn record(
        &mut self,
        number: usize,
        step: &Step,
        reverses_step: Option<usize>,
    ) -> Result<(), &'static str> {
        if step.balances.len() != self.balances.len() {
            return Err(MISMATCH);
        }
        if number > self.after {
            if step.status != "OK" {
                self.rejected += 1;
            } else if reverses_step.is_some() {
                self.cancelled += 1;
            } else {
                self.posted += 1;
            }
        }

        // Walk the opening order. Any extra, duplicate or misplaced movement
        // remains unconsumed or disagrees with the independently observed stock.
        let mut changes = step.movements.iter().peekable();
        for (row, snapshot) in self.balances.iter_mut().zip(&step.balances) {
            if let Some(change) = changes.next_if(|change| change.sku == row.sku) {
                let delta = change.delta_milli;
                if number <= self.after {
                    row.opening_milli += delta;
                } else {
                    if delta < 0 {
                        row.issued_milli -= delta;
                    } else {
                        row.returned_milli += delta;
                    }
                    self.movements.push(Movement {
                        step: number,
                        document: step.document.clone(),
                        revision: step.revision,
                        op: step.op.clone(),
                        sku: row.sku.clone(),
                        delta_milli: delta,
                        reverses_step,
                    });
                }
            }
            row.closing_milli = row.opening_milli - row.issued_milli + row.returned_milli;
            if row.sku != snapshot.sku
                || row.closing_milli < 0
                || row.closing_milli != snapshot.milli
            {
                return Err(MISMATCH);
            }
        }
        if changes.next().is_some() {
            return Err(MISMATCH);
        }
        Ok(())
    }
}

/// Select commands after the lower boundary and up to the upper boundary inclusive.
/// Step numbers remain absolute, including links to postings before the interval.
pub fn query(input: &[u8], after: usize, through: usize) -> Result<Register, &'static str> {
    from_replay(&replay(input)?, after, through)
}

// Only a freshly computed replay may supply the trace and opening balances.
pub(crate) fn from_replay(
    report: &Report,
    after: usize,
    through: usize,
) -> Result<Register, &'static str> {
    let scenario = &report.scenario;
    if after > through || through > scenario.commands.len() {
        return Err("INVALID_RANGE");
    }
    if report.trace.steps.len() != scenario.commands.len()
        || report.trace.warehouse != scenario.warehouse
    {
        return Err(MISMATCH);
    }
    let mut result = Register {
        schema: SCHEMA.into(),
        warehouse: scenario.warehouse.clone(),
        after,
        through,
        opening_count: scenario.opening.len(),
        posted: 0,
        cancelled: 0,
        rejected: 0,
        balances: scenario
            .opening
            .iter()
            .map(|item| Balance {
                sku: item.sku.clone(),
                opening_milli: item.milli,
                issued_milli: 0,
                returned_milli: 0,
                closing_milli: item.milli,
            })
            .collect(),
        movements: Vec::new(),
    };
    let mut documents = BTreeMap::<&str, Document<'_>>::new();
    for (i, (cmd, step)) in scenario
        .commands
        .iter()
        .zip(&report.trace.steps)
        .take(through)
        .enumerate()
    {
        let document = documents.entry(cmd.document.as_str()).or_default();
        let reverses = document.verify(i + 1, cmd, step)?;
        result.record(i + 1, step, reverses)?;
    }
    if serde_json::to_vec(&result).map_err(|_| MISMATCH)?.len() > MAX_REPORT {
        return Err("OUTPUT_TOO_LARGE");
    }
    Ok(result)
}

#[cfg(test)]
#[test]
fn inconsistent_reversals_and_snapshots_fail_closed() {
    let input = include_bytes!("../fixtures/expense.json");
    let mut report = replay(input).unwrap();
    let commands = &report.scenario.commands;
    let steps = &mut report.trace.steps;
    let mut doc = Document::default();
    doc.verify(1, &commands[0], &steps[0]).unwrap();
    steps[7].movements[0].delta_milli -= 1;
    assert_eq!(doc.verify(8, &commands[7], &steps[7]), Err(MISMATCH));

    let mut register = query(input, 0, 0).unwrap();
    steps[0].balances[0].milli += 1;
    assert_eq!(register.record(1, &steps[0], None), Err(MISMATCH));
}
