//! Run only the two business functions embedded from our own client module.
//! No caller can supply a program, load a library or access a file through this VM.
//! Syntax and data limits apply even to our own inputs. No fallback to the Rust ledger.

pub mod condition;
mod debugger;
mod eval;
mod parser;
pub mod stock_rule;
mod syntax;

#[cfg(test)]
mod tests;

use crate::model::{Report, Scenario, Trace};
use crate::{compare_reports, decode, ledger, Comparison, MAX_SCENARIO};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use debugger::{debug, DebugEvent, DebugFrame, DebugReport, MAX_DEBUG_BYTES};

pub(crate) const MODULE: &str =
    include_str!("../../../integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl");
const START: &str = "// rentgen.expense.logic.begin";
const END: &str = "// rentgen.expense.logic.end";
const ENTRY: &str = "рассчитатьшаги";
const COMMAND: &str = "применитькоманду";
const INVALID: &str = "BSL_INVALID_MODULE";
const OUTPUT: &str = "BSL_INVALID_RESULT";

#[derive(Debug, Serialize)]
pub struct Source {
    // The text is the evaluated fragment with LF line breaks. The digest covers
    // the full, unmodified source bytes, including any BOM or CRLF.
    pub text: String,
    pub first_line: usize,
    pub sha256: String,
}

#[derive(Debug, Serialize)]
pub struct Inspection {
    pub report: Report,
    pub source: Source,
    // One-based return location in the original module for every command.
    pub decisions: Vec<usize>,
}

#[derive(Debug, Serialize)]
pub struct Explanation {
    #[serde(flatten)]
    pub inspected: Inspection,
    #[serde(flatten)]
    pub comparison: Comparison,
}

impl Inspection {
    /// Run the independent ledger only when an explicit comparison is requested.
    pub fn explain(self) -> Result<Explanation, &'static str> {
        let scenario = &self.report.scenario;
        let reference = Report {
            scenario: scenario.clone(),
            trace: ledger::run(scenario)?,
        };
        let comparison = compare_reports(&reference, &self.report)?;
        Ok(Explanation {
            inspected: self,
            comparison,
        })
    }
}

fn extract(module: &str) -> Result<Source, &'static str> {
    let mut from = None;
    let mut to = None;
    for (index, line) in module.lines().enumerate() {
        match line {
            START if from.is_none() && to.is_none() => from = Some(index + 1),
            END if from.is_some() && to.is_none() => to = Some(index),
            START | END => return Err(INVALID),
            _ => {}
        }
    }
    let (Some(begin), Some(end)) = (from, to) else {
        return Err(INVALID);
    };
    if end <= begin {
        return Err(INVALID);
    }
    let text = module
        .lines()
        .skip(begin)
        .take(end - begin)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Source {
        text,
        first_line: begin + 1,
        sha256: format!("{:x}", Sha256::digest(module.as_bytes())),
    })
}

/// Return the exact module for a read-only debugger source request, including its BOM.
pub fn embedded_module() -> &'static str {
    MODULE
}

/// Recover the line mapping of the fragment actually executed in this build.
pub fn embedded_source() -> Result<Source, &'static str> {
    extract(MODULE)
}

fn evaluate(module: &str, scenario: Scenario) -> Result<Inspection, &'static str> {
    evaluate_with(module, scenario, None)
}

fn evaluate_with(
    module: &str,
    scenario: Scenario,
    recording: Option<&mut debugger::Recording>,
) -> Result<Inspection, &'static str> {
    // Only the input contract is shared with the ledger. No balance, status,
    // revision, movement or branch is supplied to the interpreter by the host.
    ledger::validate(&scenario)?;
    if let Some(recording) = &recording {
        if !(1..=scenario.commands.len()).contains(&recording.step) {
            return Err("INVALID_STEP");
        }
    }
    let source = extract(module)?;
    let functions = parser::parse(&source.text, source.first_line).map_err(|err| err.code)?;
    let [entry, command] = functions.as_slice() else {
        return Err(INVALID);
    };
    if entry.name != ENTRY
        || entry.params.len() != 1
        || command.name != COMMAND
        || command.params.len() != 5
    {
        return Err(INVALID);
    }
    let input = serde_json::to_value(&scenario).map_err(|_| "INVALID_SCENARIO")?;
    let (output, mut decisions) =
        eval::execute(&functions, ENTRY, input, recording).map_err(|err| err.code)?;
    // Nested calls return first. Keep the trace tied to the actual routine,
    // rather than inferring a location by looking up a status string.
    match decisions.pop() {
        Some(line) if line > entry.line && line < command.line => {}
        _ => return Err(OUTPUT),
    }
    if decisions.len() != scenario.commands.len() || decisions.iter().any(|&n| n <= command.line) {
        return Err(OUTPUT);
    }
    let trace = Trace::deserialize(&output).map_err(|_| OUTPUT)?;
    // Serde also accepts positional arrays for structs. A positional array
    // returned by the form would be a wire change even with identical values.
    if trace.steps.len() != decisions.len()
        || serde_json::to_value(&trace).map_err(|_| OUTPUT)? != output
    {
        return Err(OUTPUT);
    }
    Ok(Inspection {
        report: Report { scenario, trace },
        source,
        decisions,
    })
}

/// Evaluate the embedded source afresh. Inputs contain only the opening stock
/// and requested commands. The caller cannot supply a previous result.
pub fn inspect(input: &[u8]) -> Result<Inspection, &'static str> {
    evaluate(
        MODULE,
        decode(input, MAX_SCENARIO).ok_or("INVALID_SCENARIO")?,
    )
}
