//! Record the command selected by its call ordinal. The executable source
//! and watched paths are fixed at build time.
use super::syntax::{Fault, Outcome};
use super::{
    decode, evaluate_with, Scenario, Source, COMMAND, ENTRY, MAX_SCENARIO, MODULE, OUTPUT,
};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// Includes the embedded source and the entire event stream in compact JSON.
pub const MAX_DEBUG_BYTES: usize = 1024 * 1024;
const MAX_EVENTS: usize = 768;
const MAX_LOCALS: usize = 32;

#[derive(Debug, Serialize)]
pub struct DebugReport {
    pub step: usize,
    pub source: Source,
    pub decision: usize,
    pub events: Vec<DebugEvent>,
}

#[derive(Debug, Serialize)]
pub struct DebugEvent {
    pub line: usize,
    /// Current frame first, followed by the suspended call site.
    pub stack: [DebugFrame; 2],
    /// Bounded scalar projections of the current frame, before the statement.
    pub locals: BTreeMap<String, Value>,
}

#[derive(Debug, Serialize)]
pub struct DebugFrame {
    pub function: &'static str,
    pub line: usize,
}

pub(super) struct Recording {
    pub(super) step: usize,
    calls: usize,
    depth: usize,
    selected: Option<usize>,
    remaining: usize,
    events: Vec<DebugEvent>,
}

impl Recording {
    pub(super) fn enter(&mut self, function: &str, line: usize) -> Outcome<()> {
        match (self.depth, function) {
            (0, ENTRY) => {}
            (1, COMMAND) => {
                self.calls += 1;
                self.selected = (self.calls == self.step).then_some(line);
            }
            _ => return Err(Fault { code: OUTPUT, line }),
        }
        self.depth += 1;
        Ok(())
    }

    pub(super) fn leave(&mut self) {
        self.selected = None;
        self.depth -= 1;
    }

    pub(super) fn before(
        &mut self,
        line: usize,
        snapshot: impl FnOnce() -> Outcome<BTreeMap<String, Value>>,
    ) -> Outcome<()> {
        let Some(caller) = self.selected else {
            return Ok(());
        };
        let limit = Fault {
            code: "BSL_LIMIT",
            line,
        };
        if self.events.len() == MAX_EVENTS {
            return Err(limit);
        }
        let locals = snapshot()?;
        if locals.len() > MAX_LOCALS {
            return Err(limit);
        }
        let event = DebugEvent {
            line,
            stack: [
                DebugFrame {
                    function: "ПрименитьКоманду",
                    line,
                },
                DebugFrame {
                    function: "РассчитатьШаги",
                    line: caller,
                },
            ],
            locals,
        };
        // Include one separator per event. The extra byte on the first event
        // also covers a trailing newline when the CLI prints compact JSON.
        let size = serde_json::to_vec(&event)
            .map_err(|_| Fault { code: OUTPUT, line })?
            .len();
        self.remaining = self.remaining.checked_sub(size + 1).ok_or(limit)?;
        self.events.push(event);
        Ok(())
    }
}

/// Replay the embedded program, recording one command (numbered from one).
pub fn debug(input: &[u8], step: usize) -> Result<DebugReport, &'static str> {
    let scenario = decode(input, MAX_SCENARIO).ok_or("INVALID_SCENARIO")?;
    record(MODULE, scenario, step)
}

pub(super) fn record(
    module: &str,
    scenario: Scenario,
    step: usize,
) -> Result<DebugReport, &'static str> {
    record_with_report(module, scenario, step).map(|(recording, _)| recording)
}

pub(super) fn record_with_report(
    module: &str,
    scenario: Scenario,
    step: usize,
) -> Result<(DebugReport, crate::model::Report), &'static str> {
    let mut recording = Recording {
        step,
        calls: 0,
        depth: 0,
        selected: None,
        remaining: MAX_DEBUG_BYTES,
        events: Vec::new(),
    };
    let inspection = evaluate_with(module, scenario, Some(&mut recording))?;
    let decision = inspection.decisions[step - 1];
    if recording.calls != inspection.decisions.len()
        || recording.events.last().map(|event| event.line) != Some(decision)
    {
        return Err(OUTPUT);
    }
    let mut report = DebugReport {
        step,
        source: inspection.source,
        decision,
        events: Vec::new(),
    };
    // The empty array accounts for both brackets; entries were charged above.
    if serde_json::to_vec(&report).map_err(|_| OUTPUT)?.len() > recording.remaining {
        return Err("BSL_LIMIT");
    }
    report.events = recording.events;
    Ok((report, inspection.report))
}
