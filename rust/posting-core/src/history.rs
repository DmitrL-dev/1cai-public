//! One warehouse's ordered requests. Receipts are reconstructed from the journal.

use crate::ledger::{run, valid_code};
use crate::model::{Command, Report, Scenario, Step};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

mod quantity;

const QUANTITY_SCHEMA: &str = "rentgen.expense.history/3";

pub const MAX_COMMANDS: usize = crate::ledger::MAX_COMMANDS;
const HISTORY_SCHEMA: &str = "rentgen.expense.history/1";
const SHARED_SCHEMA: &str = "rentgen.expense.history/2";
const CORRUPT: &str = "CORRUPT_HISTORY";

/// Linux service identities admitted to new access policies and quantity grants.
/// Preserve historical U keys independently of the current access rules.
pub fn valid_channel_uid(uid: u32) -> bool {
    (1..=2_147_483_647).contains(&uid) && uid != 65_534
}

/// The caller authenticates the peer separately. Never deserialize this choice
/// from an operation. A colon cannot occur in any valid owner or local ID.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RequestScope {
    Owner,
    Peer(u32),
    Quantity(u32),
}

impl RequestScope {
    pub fn key(self, id: &str) -> Result<String, &'static str> {
        if !valid_code(id) {
            return Err("INVALID_OPERATION");
        }
        match self {
            Self::Owner => Ok(id.to_owned()),
            Self::Peer(0 | u32::MAX) => Err("INVALID_OPERATION"),
            Self::Quantity(uid) if !valid_channel_uid(uid) => Err("INVALID_OPERATION"),
            Self::Quantity(uid) => Ok(format!("Q{uid}:{id}")),
            Self::Peer(uid) => Ok(format!("U{uid}:{id}")),
        }
    }
}

fn peer_scope(key: &str) -> Option<RequestScope> {
    let (principal, local) = key.split_once(':')?;
    let scope = if let Some(uid) = principal.strip_prefix('U') {
        RequestScope::Peer(uid.parse().ok()?)
    } else {
        RequestScope::Quantity(principal.strip_prefix('Q')?.parse().ok()?)
    };
    (scope.key(local).ok()? == key).then_some(scope)
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    pub warehouse: String,
    pub request_id: String,
    pub command: Command,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct History {
    pub schema: String,
    pub initial: Scenario,
    pub entries: Vec<Operation>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub schema: String,
    pub request_id: String,
    /// One-based position of the original request, including business rejections.
    pub position: usize,
    pub step: Step,
}

impl Operation {
    /// Stable request namespace in a validated history. Owner requests do
    /// not belong to a channel user. This does not grant access to a peer.
    pub fn history_uid(&self) -> Result<Option<u32>, &'static str> {
        if valid_code(&self.request_id) {
            return Ok(None);
        }
        match peer_scope(&self.request_id) {
            Some(RequestScope::Peer(uid) | RequestScope::Quantity(uid)) => Ok(Some(uid)),
            _ => Err(CORRUPT),
        }
    }
}

impl History {
    pub fn new(initial: Scenario) -> Result<Self, &'static str> {
        if !initial.commands.is_empty() {
            return Err("INVALID_SCENARIO");
        }
        run(&initial)?;
        Ok(Self {
            schema: HISTORY_SCHEMA.into(),
            initial,
            entries: Vec::new(),
        })
    }

    /// Revalidate the entire journal, including histories supplied by a caller.
    pub fn report(&self) -> Result<Report, &'static str> {
        if !self.initial.commands.is_empty() || self.entries.len() > MAX_COMMANDS {
            return Err(CORRUPT);
        }
        let mut ids = BTreeSet::new();
        let mut expected = HISTORY_SCHEMA;
        for entry in &self.entries {
            if !valid_code(&entry.request_id) {
                match peer_scope(&entry.request_id) {
                    Some(RequestScope::Quantity(_)) => expected = QUANTITY_SCHEMA,
                    Some(RequestScope::Peer(_)) if expected == HISTORY_SCHEMA => {
                        expected = SHARED_SCHEMA
                    }
                    Some(RequestScope::Peer(_)) => {}
                    _ => return Err(CORRUPT),
                }
            }
            if entry.warehouse != self.initial.warehouse || !ids.insert(entry.request_id.as_str()) {
                return Err(CORRUPT);
            }
        }
        if self.schema != expected {
            return Err(CORRUPT);
        }
        let mut scenario = self.initial.clone();
        scenario.commands = self.entries.iter().map(|e| e.command.clone()).collect();
        let trace = run(&scenario).map_err(|_| CORRUPT)?;
        if expected == QUANTITY_SCHEMA {
            quantity::validate(&self.entries, &trace.steps)?;
        }
        Ok(Report { scenario, trace })
    }

    /// Return the original receipt and whether this call appended the request.
    /// Business rejections occupy a position and can be replayed.
    pub fn apply(&mut self, op: Operation) -> Result<(Receipt, bool), &'static str> {
        self.apply_scoped(RequestScope::Owner, op)
    }

    pub fn apply_scoped(
        &mut self,
        scope: RequestScope,
        mut op: Operation,
    ) -> Result<(Receipt, bool), &'static str> {
        let Report {
            mut scenario,
            trace,
        } = self.report()?;
        if matches!(scope, RequestScope::Quantity(_)) {
            return Err("INVALID_OPERATION"); // use apply_quantity_pair for atomic publication
        }
        op.request_id = scope.key(&op.request_id)?;
        if self.schema == QUANTITY_SCHEMA && quantity::reserved(&self.entries, &op.request_id) {
            return Err("REQUEST_CONFLICT");
        }
        // Validate the wire fields even for conflicts and full journals. Only the
        // final replay below determines the actual business outcome.
        let single = Scenario {
            warehouse: op.warehouse.clone(),
            commands: vec![op.command.clone()],
            ..self.initial.clone()
        };
        run(&single).map_err(|_| "INVALID_OPERATION")?;
        if op.warehouse != self.initial.warehouse {
            return Err("WAREHOUSE_MISMATCH");
        }

        let existing = self
            .entries
            .iter()
            .position(|e| e.request_id == op.request_id);
        let (index, step) = if let Some(index) = existing {
            if self.entries[index] != op {
                return Err("REQUEST_CONFLICT");
            }
            (index, trace.steps.get(index).cloned().ok_or(CORRUPT)?)
        } else {
            if self.entries.len() == MAX_COMMANDS {
                return Err("HISTORY_FULL");
            }
            scenario.commands.push(op.command.clone());
            let mut updated = run(&scenario).map_err(|_| "INVALID_OPERATION")?;
            (self.entries.len(), updated.steps.pop().ok_or(CORRUPT)?)
        };
        let receipt = Receipt {
            schema: "rentgen.expense.receipt/1".into(),
            request_id: op.request_id.clone(),
            position: index + 1,
            step,
        };
        let appended = existing.is_none();
        if appended {
            if matches!(scope, RequestScope::Peer(_)) && self.schema == HISTORY_SCHEMA {
                self.schema = SHARED_SCHEMA.into();
            }
            self.entries.push(op);
        }
        Ok((receipt, appended))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Balance, Line};

    fn initial() -> Scenario {
        Scenario {
            schema: "rentgen.expense/1".into(),
            warehouse: "W".into(),
            opening: vec![Balance {
                sku: "A".into(),
                milli: 3,
            }],
            commands: vec![],
        }
    }

    fn post(id: &str, document: &str, milli: i64) -> Operation {
        Operation {
            warehouse: "W".into(),
            request_id: id.into(),
            command: Command {
                op: "post".into(),
                document: document.into(),
                expected_revision: 0,
                lines: vec![Line {
                    sku: "A".into(),
                    milli,
                }],
            },
        }
    }

    fn unchanged_on_error(history: &mut History, op: Operation, error: &'static str) {
        let before = history.clone();
        assert_eq!(history.apply(op), Err(error));
        assert_eq!(*history, before);
    }

    #[test]
    fn retries_return_the_original_step_even_after_stock_is_restored() {
        let mut history = History::new(initial()).unwrap();
        let first = post("R-1", "D", 3);
        let second = post("R_2", "E", 1);
        let (accepted, added) = history.apply(first.clone()).unwrap();
        assert!(added);
        assert_eq!(accepted.schema, "rentgen.expense.receipt/1");
        assert_eq!(accepted.request_id, "R-1");
        assert_eq!(accepted.position, 1);
        assert_eq!(accepted.step.status, "OK");
        let (rejected, added) = history.apply(second.clone()).unwrap();
        assert!(added);
        assert_eq!(rejected.position, 2);
        assert_eq!(rejected.step.status, "INSUFFICIENT_STOCK");
        assert_eq!(rejected.step.balances, accepted.step.balances);

        let undo = Operation {
            warehouse: "W".into(),
            request_id: "R3".into(),
            command: Command {
                op: "cancel".into(),
                document: "D".into(),
                expected_revision: 1,
                lines: vec![],
            },
        };
        let (restored, _) = history.apply(undo).unwrap();
        assert_eq!(restored.step.balances, initial().opening);
        let mut loaded: History =
            serde_json::from_slice(&serde_json::to_vec(&history).unwrap()).unwrap();
        assert_eq!(loaded.apply(first), Ok((accepted, false)));
        assert_eq!(loaded.apply(second), Ok((rejected, false)));
        assert_eq!(loaded, history);
        let report = loaded.report().unwrap();
        assert_eq!(report.scenario.commands.len(), 3);
        assert_eq!(report.trace.steps[2], restored.step);
        assert_eq!(
            loaded.apply(post("R4", "E", 1)).unwrap().0.step.status,
            "OK"
        );
    }

    #[test]
    fn old_owner_ids_and_scoped_requests_cannot_alias_across_restarts() {
        let mut history = History::new(initial()).unwrap();
        let owner = post("U22102-ORDER", "D", 1);
        let local = post("ORDER", "D", 1);
        let first = history.apply(owner.clone()).unwrap().0;
        assert_eq!(history.schema, HISTORY_SCHEMA);
        let peer = RequestScope::Peer(22102);
        let second = history.apply_scoped(peer, local.clone()).unwrap().0;
        assert_eq!(second.request_id, "U22102:ORDER");
        assert_eq!((first.position, second.position), (1, 2));
        assert_eq!(history.schema, SHARED_SCHEMA);
        let mut saved: History =
            serde_json::from_slice(&serde_json::to_vec(&history).unwrap()).unwrap();
        assert_eq!(saved.apply(owner), Ok((first, false)));
        assert_eq!(saved.apply_scoped(peer, local), Ok((second, false)));
        unchanged_on_error(
            &mut saved,
            post("U22102:ORDER", "D", 1),
            "INVALID_OPERATION",
        );
        for uid in [65_534, 2_147_483_648] {
            let mut historical = saved.clone();
            historical.entries[1].request_id = format!("U{uid}:ORDER");
            assert!(historical.report().is_ok());
            assert_eq!(
                RequestScope::Quantity(uid).key("ORDER"),
                Err("INVALID_OPERATION")
            );
        }
        saved.schema = HISTORY_SCHEMA.into();
        assert_eq!(saved.report(), Err(CORRUPT));
        saved.schema = SHARED_SCHEMA.into();
        for id in [
            "U022102:ORDER",
            "U+22102:ORDER",
            "U0:ORDER",
            "U4294967295:X",
            "U1:U2:X",
            "U1:",
            "OWNER",
        ] {
            saved.entries[1].request_id = id.into();
            assert_eq!(saved.report(), Err(CORRUPT));
        }
    }

    #[test]
    fn validation_and_request_conflicts_do_not_consume_a_position() {
        let mut history = History::new(initial()).unwrap();
        let id = "A".repeat(32);
        history.apply(post(&id, "D", 2)).unwrap();
        let long_id = "A".repeat(33);
        for bad in ["", "lower", "A B", "Ä", long_id.as_str()] {
            unchanged_on_error(&mut history, post(bad, "D", 1), "INVALID_OPERATION");
        }
        let mut foreign = post(&id, "D", 2);
        foreign.warehouse.clear();
        unchanged_on_error(&mut history, foreign.clone(), "INVALID_OPERATION");
        foreign.warehouse = "OTHER".into();
        unchanged_on_error(&mut history, foreign, "WAREHOUSE_MISMATCH");
        unchanged_on_error(&mut history, post(&id, "D", 0), "INVALID_OPERATION");
        // The same total split across two lines is a different request.
        let mut split = post(&id, "D", 1);
        split.command.lines.push(split.command.lines[0].clone());
        unchanged_on_error(&mut history, split, "REQUEST_CONFLICT");
        let mut changed = post(&id, "D", 2);
        changed.command.expected_revision = 1;
        unchanged_on_error(&mut history, changed, "REQUEST_CONFLICT");
    }

    #[test]
    fn full_history_still_accepts_retries_and_detects_conflicts() {
        let mut history = History::new(initial()).unwrap();
        let first = post("0", "D", 1);
        let (original, _) = history.apply(first.clone()).unwrap();
        for i in 1..MAX_COMMANDS {
            let (receipt, added) = history.apply(post(&i.to_string(), "E", 3)).unwrap();
            assert!(added);
            assert_eq!(receipt.position, i + 1);
            assert_eq!(receipt.step.status, "INSUFFICIENT_STOCK");
        }
        assert_eq!(history.apply(first), Ok((original, false)));
        assert_eq!(history.entries.len(), 64);
        unchanged_on_error(&mut history, post("0", "D", 2), "REQUEST_CONFLICT");
        unchanged_on_error(&mut history, post("NEW", "E", 0), "INVALID_OPERATION");
        unchanged_on_error(&mut history, post("NEW", "E", 1), "HISTORY_FULL");
    }

    #[test]
    fn untrusted_initial_state_and_journal_are_checked_before_every_retry() {
        let op = post("R", "D", 1);
        let mut bad = initial();
        bad.commands.push(op.command.clone());
        assert_eq!(History::new(bad), Err("INVALID_SCENARIO"));
        let mut bad = initial();
        bad.opening.clear();
        assert_eq!(History::new(bad), Err("INVALID_SCENARIO"));

        let mut valid = History::new(initial()).unwrap();
        valid.apply(op.clone()).unwrap();
        valid.apply(post("S", "E", 1)).unwrap();
        let corruptions: &[fn(&mut History)] = &[
            |h| h.schema.clear(),
            |h| h.initial.commands.push(post("T", "D", 1).command),
            |h| h.initial.opening[0].milli = -1,
            |h| h.entries[1].warehouse = "OTHER".into(),
            |h| h.entries[1].request_id = "R".into(),
            |h| h.entries[1].request_id.clear(),
            |h| h.entries[1].command.lines.clear(),
            |h| {
                h.entries = (0..=MAX_COMMANDS)
                    .map(|i| post(&i.to_string(), "D", 1))
                    .collect()
            },
        ];
        for mutate in corruptions {
            let mut history = valid.clone();
            mutate(&mut history);
            assert_eq!(history.report(), Err("CORRUPT_HISTORY"));
            unchanged_on_error(&mut history, op.clone(), "CORRUPT_HISTORY");
        }
    }
}
