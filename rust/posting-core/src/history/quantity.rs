//! Restricted replacements use a distinct request key. Check the full pair on
//! every replay, even when the original access policy is no longer available.
use super::{
    peer_scope, Command, History, Operation, Receipt, RequestScope, Step, CORRUPT, MAX_COMMANDS,
    QUANTITY_SCHEMA,
};
use crate::ledger::{valid_code, CANCEL, POST};

const CONFLICT: &str = "REQUEST_CONFLICT";

fn valid_id(id: &str) -> bool {
    valid_code(id)
        && id.len() <= crate::ledger::MAX_CODE_LEN - 2
        && !id.ends_with("-C")
        && !id.ends_with("-P")
}

fn base_id(local: &str) -> &str {
    local
        .strip_suffix("-C")
        .or_else(|| local.strip_suffix("-P"))
        .unwrap_or(local)
}

// A change of roles cannot turn an earlier full correction into a restricted
// retry (or turn the restricted reply into a full warehouse receipt).
pub(super) fn reserved(entries: &[Operation], key: &str) -> bool {
    let Some((principal, local)) = key.split_once(':') else {
        return false;
    };
    let Some(uid) = principal.strip_prefix('U') else {
        return false;
    };
    let cancel = format!("Q{uid}:{}-C", base_id(local));
    entries.iter().any(|item| item.request_id == cancel)
}

fn one_change(before: &Command, after: &Command) -> bool {
    if before.lines.len() != after.lines.len() {
        return false;
    }
    let mut changed = 0;
    for (a, b) in before.lines.iter().zip(&after.lines) {
        if a.sku != b.sku {
            return false;
        }
        changed += usize::from(a.milli != b.milli);
    }
    changed == 1
}

pub(super) fn validate(entries: &[Operation], steps: &[Step]) -> Result<(), &'static str> {
    let mut i = 0;
    while i < entries.len() {
        let key = entries[i].request_id.as_str();
        let Some(RequestScope::Quantity(_)) = peer_scope(key) else {
            if reserved(entries, key) {
                return Err(CORRUPT);
            }
            i += 1;
            continue;
        };
        let stem = key.strip_suffix("-C").ok_or(CORRUPT)?;
        let (_, local) = stem.split_once(':').ok_or(CORRUPT)?;
        let next = entries.get(i + 1).ok_or(CORRUPT)?;
        if !valid_id(local) || next.request_id.strip_suffix("-P") != Some(stem) {
            return Err(CORRUPT);
        }
        let cancel = &steps[i];
        let post = &steps[i + 1];
        if cancel.op != CANCEL
            || cancel.status != "OK"
            || post.op != POST
            || post.status != "OK"
            || cancel.document != post.document
        {
            return Err(CORRUPT);
        }
        // Replay preserves rejected attempts. Find the posting this cancellation
        // actually reversed, not the last attempted issue of the same number.
        let prior = steps[..i]
            .iter()
            .rposition(|step| step.document == cancel.document && step.status == "OK")
            .ok_or(CORRUPT)?;
        if !steps[prior].posted || !one_change(&entries[prior].command, &next.command) {
            return Err(CORRUPT);
        }
        i += 2;
    }
    Ok(())
}

impl History {
    /// Both commands must already have passed the correction calculation.
    /// No half-pair enters even the caller's in-memory history on failure.
    pub fn apply_quantity_pair(
        &mut self,
        uid: u32,
        id: &str,
        cancel: &Command,
        post: &Command,
    ) -> Result<([Receipt; 2], bool), &'static str> {
        let report = self.report()?;
        if !valid_id(id) {
            return Err("INVALID_REQUEST_ID");
        }
        let scope = RequestScope::Quantity(uid);
        let operation = |suffix: &str, command: &Command| -> Result<Operation, &'static str> {
            Ok(Operation {
                warehouse: self.initial.warehouse.clone(),
                request_id: scope.key(&format!("{id}-{suffix}"))?,
                command: command.clone(),
            })
        };
        let pair = [operation("C", cancel)?, operation("P", post)?];
        let first = self
            .entries
            .iter()
            .position(|item| item.request_id == pair[0].request_id);
        let start = first.unwrap_or(self.entries.len());
        let steps = if first.is_some() {
            if self.entries.get(start..start + 2) != Some(pair.as_slice()) {
                return Err(CONFLICT);
            }
            report.trace.steps
        } else {
            if self.entries.len() + 2 > MAX_COMMANDS {
                return Err("HISTORY_FULL");
            }
            let mut candidate = self.clone();
            candidate.schema = QUANTITY_SCHEMA.into();
            candidate.entries.extend(pair);
            let checked = candidate.report().map_err(|_| CONFLICT)?;
            *self = candidate;
            checked.trace.steps
        };
        let receipts = [start, start + 1].map(|index| Receipt {
            schema: "rentgen.expense.receipt/1".into(),
            request_id: self.entries[index].request_id.clone(),
            position: index + 1,
            step: steps[index].clone(),
        });
        Ok((receipts, first.is_none()))
    }
}
