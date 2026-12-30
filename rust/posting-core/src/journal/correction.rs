//! A correction occupies two request slots in the same scope and publication.
use super::*;
use rentgen_posting_core::{
    correction::{calculate, Correction},
    ledger::valid_code,
    model::{Command, Scenario},
};

const CONFLICT: &str = "REQUEST_CONFLICT";

#[derive(Debug, Eq, PartialEq, Serialize)]
pub(super) struct Summary {
    schema: &'static str,
    request_id: String,
    base_sha256: String,
    pub(super) scenario_sha256: String,
    pub(super) cancel: Receipt,
    pub(super) post: Receipt,
}

fn sha256(scenario: &Scenario) -> Result<String> {
    // Same typed bytes as application::attest, without the CLI's trailing LF.
    Ok(digest(&serde_json::to_vec(scenario).map_err(|_| CORRUPT)?))
}

pub(super) fn apply(dir: &Path, id: &OsStr, base: &OsStr, change: &Correction) -> Result<Summary> {
    let lock = Locked::open(dir)?;
    apply_locked(&lock, lock.load()?, RequestScope::Owner, id, base, change)
}

pub(super) fn apply_locked(
    lock: &Locked,
    mut history: History,
    scope: RequestScope,
    id: &OsStr,
    base: &OsStr,
    change: &Correction,
) -> Result<Summary> {
    let id = id
        .to_str()
        .filter(|id| id.len() <= 30 && valid_code(id))
        .ok_or("INVALID_REQUEST_ID")?;
    let base = base
        .to_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .ok_or("INVALID_SCENARIO_HASH")?;
    let cancel_id = format!("{id}-C");
    let post_id = format!("{id}-P");

    let mut before = history.report()?.scenario;
    let position = |key: &str| history.entries.iter().position(|e| e.request_id == key);
    let retry = match (
        position(&scope.key(&cancel_id)?),
        position(&scope.key(&post_id)?),
    ) {
        (None, None) => false,
        (Some(c), Some(p)) if c + 1 == p => {
            // A retry refers to the original prefix even after later requests.
            before.commands.truncate(c);
            true
        }
        _ => return Err(CONFLICT),
    };
    if sha256(&before)? != base {
        return Err(if retry { CONFLICT } else { "STALE_SCENARIO" });
    }

    let after = calculate(&before, change)
        .map_err(|err| if retry { CONFLICT } else { err })?
        .scenario;
    let Some([cancel, post]) = after.commands.get(before.commands.len()..) else {
        return Err(CORRUPT);
    };
    let [cancel, post] = if let RequestScope::Quantity(uid) = scope {
        let (pair, appended) = history.apply_quantity_pair(uid, id, cancel, post)?;
        if appended == retry {
            return Err(CONFLICT);
        }
        pair
    } else {
        // History::apply compares the entire operation on retry, including line
        // order, and reconstructs its original one-based receipt. Neither call
        // touches disk, even if the second request conflicts or fails.
        let mut receipt = |request_id: String, command: &Command| {
            let (receipt, appended) = history.apply_scoped(
                scope,
                Operation {
                    warehouse: change.warehouse.clone(),
                    request_id,
                    command: command.clone(),
                },
            )?;
            if appended == retry || receipt.step.status != "OK" {
                return Err(CONFLICT);
            }
            Ok(receipt)
        };
        [receipt(cancel_id, cancel)?, receipt(post_id, post)?]
    };
    let summary = Summary {
        schema: "rentgen.expense.correction/1",
        request_id: scope.key(id)?,
        base_sha256: base.into(),
        scenario_sha256: sha256(&after)?,
        cancel,
        post,
    };
    if retry {
        lock.durable()?;
    } else {
        lock.write(&history)?;
    }
    Ok(summary)
}
