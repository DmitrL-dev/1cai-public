//! Compare visits rather than sets of line numbers. In particular, rejecting
//! the second SKU can follow the very same guard as accepting the first one.
use super::{step, StepComparison, StepExecution, OUTPUT};
use crate::bsl::{DebugEvent, DebugReport};
use crate::MAX_REPORT;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct PathComparison {
    pub schema: &'static str,
    pub comparison: StepComparison,
    pub original_lines: Vec<usize>,
    pub edited_lines: Vec<usize>,
    /// Number of equal line visits at the start, including the last shared
    /// condition. Equal paths say nothing about operand values or provenance.
    pub common: usize,
    pub split: Option<Transition>,
}

#[derive(Debug, Serialize)]
pub struct Transition {
    pub line: usize,
    /// One-based visit to this line, independent of other lines in the loop.
    pub visit: usize,
    pub original_next: usize,
    pub edited_next: usize,
    pub condition: Condition,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Condition {
    Revision,
    Stock,
    Movement {
        sku: String,
        original_milli: Option<i64>,
        edited_milli: Option<i64>,
    },
    Other,
}

fn volume(
    event: &DebugEvent,
    side: &StepExecution,
    sku: &str,
) -> Result<Option<i64>, &'static str> {
    if event
        .locals
        .get("Позиция.sku")
        .and_then(|value| value.as_str())
        != Some(sku)
    {
        return Err(OUTPUT);
    }
    let value = event.locals.get("Объем").ok_or(OUTPUT)?;
    let amount = if value.is_null() {
        None
    } else {
        Some(value.as_i64().ok_or(OUTPUT)?)
    };
    let movement = side
        .result
        .movements
        .iter()
        .find(|m| m.sku == sku)
        .map(|m| m.delta_milli.checked_abs().ok_or(OUTPUT))
        .transpose()?;
    if amount != movement || amount.is_some_and(|n| n <= 0) {
        return Err(OUTPUT);
    }
    Ok(amount)
}

fn condition(
    pair: &StepComparison,
    original: &DebugReport,
    edited: &DebugReport,
    index: usize,
    visit: usize,
) -> Result<Condition, &'static str> {
    let a = &original.events[index];
    let b = &edited.events[index];
    if a.line == pair.line {
        let left = pair.original.checks.get(visit - 1).ok_or(OUTPUT)?;
        let right = pair.edited.checks.get(visit - 1).ok_or(OUTPUT)?;
        if left.sku != right.sku
            || left.requested_milli != right.requested_milli
            || (left.requested_milli > left.available_milli)
                == (right.requested_milli >= right.available_milli)
        {
            return Err(OUTPUT);
        }
        return Ok(Condition::Stock);
    }
    let source = &original.source;
    let line = a.line.checked_sub(source.first_line).ok_or(OUTPUT)?;
    let statement = source.text.lines().nth(line).ok_or(OUTPUT)?.trim();
    match statement {
        "Если Действие.expected_revision <> Состояние.Ревизия Тогда" =>
        {
            if (pair.original.revision_before == pair.expected_revision)
                == (pair.edited.revision_before == pair.expected_revision)
            {
                return Err(OUTPUT);
            }
            Ok(Condition::Revision)
        }
        "Если Объем <> Неопределено Тогда" => {
            let sku = a
                .locals
                .get("Позиция.sku")
                .and_then(|v| v.as_str())
                .ok_or(OUTPUT)?;
            let original_milli = volume(a, &pair.original, sku)?;
            let edited_milli = volume(b, &pair.edited, sku)?;
            if original_milli.is_some() == edited_milli.is_some() {
                return Err(OUTPUT);
            }
            Ok(Condition::Movement {
                sku: sku.to_owned(),
                original_milli,
                edited_milli,
            })
        }
        _ => Ok(Condition::Other),
    }
}

/// A single evaluation of each version supplies both the result and its path.
/// Neither line lists nor previous reports are accepted as input.
pub fn compare_path(input: &[u8], step: usize) -> Result<PathComparison, &'static str> {
    let (comparison, original, edited) = step::recordings(input, step)?;
    let lines = |r: &DebugReport| r.events.iter().map(|e| e.line).collect::<Vec<_>>();
    let original_lines = lines(&original);
    let edited_lines = lines(&edited);
    let common = original_lines
        .iter()
        .zip(&edited_lines)
        .take_while(|(a, b)| a == b)
        .count();
    // Both traces run the same entry and end on a return. A strict prefix
    // would mean one execution continued after the other returned on that line.
    let split = match (original_lines.get(common), edited_lines.get(common)) {
        (None, None) => None,
        (Some(&original_next), Some(&edited_next)) if common > 0 => {
            let line = original_lines[common - 1];
            let visit = original_lines[..common]
                .iter()
                .filter(|&&item| item == line)
                .count();
            Some(Transition {
                line,
                visit,
                original_next,
                edited_next,
                condition: condition(&comparison, &original, &edited, common - 1, visit)?,
            })
        }
        _ => return Err(OUTPUT),
    };
    let report = PathComparison {
        schema: "rentgen.expense.stock-path/1",
        comparison,
        original_lines,
        edited_lines,
        common,
        split,
    };
    if serde_json::to_vec(&report).map_err(|_| OUTPUT)?.len() > MAX_REPORT {
        return Err("OUTPUT_TOO_LARGE");
    }
    Ok(report)
}
