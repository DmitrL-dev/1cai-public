//! One authorized line, expressed as an atomic correction of the original form.
use super::{active_form, check_id, correction, Correction, History, Locked, RequestScope, Result};
use serde::Serialize;
use std::ffi::OsStr;

const CONFLICT: &str = "REQUEST_CONFLICT";
const STALE: &str = "STALE_REVISION";

#[derive(Serialize)]
pub(super) struct Receipt {
    schema: &'static str,
    document: String,
    revision: u32,
    posted: bool,
    line: usize,
    new_milli: i64,
}

pub(super) fn apply(
    lock: &Locked,
    history: History,
    uid: u32,
    request_id: String,
    document: String,
    expected_revision: u32,
    line: usize,
    new_milli: i64,
) -> Result<Receipt> {
    let scope = RequestScope::Quantity(uid);
    check_id(&history, scope, &request_id, true)?;
    let mut before = history.report()?;
    let position = |suffix: &str| -> Result<Option<usize>> {
        let key = scope.key(&format!("{request_id}-{suffix}"))?;
        Ok(history.entries.iter().position(|op| op.request_id == key))
    };
    // The first Q pair can change the history schema. Truncate only the
    // validated replay so the original history remains intact for apply_locked.
    let retry = match (position("C")?, position("P")?) {
        (None, None) => false,
        (Some(c), Some(p)) if c + 1 == p => {
            before.scenario.commands.truncate(c);
            before.trace.steps.truncate(c);
            true
        }
        _ => return Err(CONFLICT),
    };
    let mismatch = if retry { CONFLICT } else { STALE };
    let mut form = active_form(&before, &document).map_err(|e| match e {
        "NOT_POSTED" => mismatch,
        _ => e,
    })?;
    if form.revision != expected_revision {
        return Err(mismatch);
    }
    // The original lines preserve repeated SKUs. No-op edits would lose the
    // identity of the selected line when replaying the resulting pair.
    let index = line.checked_sub(1).ok_or(mismatch)?;
    let target = form.lines.get_mut(index).ok_or(mismatch)?;
    if target.milli == new_milli {
        return Err(if retry {
            CONFLICT
        } else {
            "INVALID_CORRECTION"
        });
    }
    target.milli = new_milli;
    let change = Correction {
        warehouse: form.warehouse,
        document: form.document,
        expected_revision,
        lines: form.lines,
    };
    // issue() computed the canonical scenario digest before the line edit.
    let receipt = correction::apply_locked(
        lock,
        history,
        scope,
        OsStr::new(&request_id),
        OsStr::new(&form.scenario_sha256),
        &change,
    )
    .map_err(|e| match e {
        "HISTORY_FULL" => "SERVICE_UNAVAILABLE",
        "NOT_POSTED" => STALE,
        _ => e,
    })?;
    let step = receipt.post.step;
    if step.status != "OK"
        || step.op != "post"
        || step.document != document
        || !step.posted
        || expected_revision.checked_add(2) != Some(step.revision)
    {
        return Err("COMMIT_UNKNOWN");
    }
    Ok(Receipt {
        schema: "rentgen.expense.quantity/1",
        document,
        revision: step.revision,
        posted: true,
        line,
        new_milli,
    })
}
