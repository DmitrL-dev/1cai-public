//! A restored backup contains request namespaces, never access rights.
//! Bind current kernel UIDs to those namespaces once, before granting roles.
//! The backup itself and previously issued receipts remain byte-identical.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const SCHEMA: &str = "rentgen.expense.access/2";
const BAD_MAP: &str = "INVALID_IDENTITIES";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    uid: u32,
    history_uid: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    warehouse: String,
    backup_sha256: String,
    users: Vec<Identity>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Identities {
    backup_sha256: String,
    history_schema: String,
    entries: usize,
    users: Vec<Identity>,
}

#[derive(Serialize)]
struct ActorCount {
    history_uid: u32,
    entries: usize,
}

/// Only the owner may list historical request namespaces. No names, roles,
/// document contents or local user suggestions are inferred from a backup.
#[derive(Serialize)]
pub(in crate::journal) struct Inventory {
    schema: &'static str,
    warehouse: String,
    backup_sha256: String,
    history_schema: String,
    entries: usize,
    owner_entries: usize,
    users: Vec<ActorCount>,
}

pub(in crate::journal) fn inventory(dir: &Path) -> Result<Inventory> {
    let lock = Locked::open(dir)?;
    let history = lock.load()?;
    let backup_sha256 = backup::fingerprint(&history)?;
    let mut counts = BTreeMap::new();
    let mut owner_entries = 0;
    for entry in &history.entries {
        match entry.history_uid()? {
            Some(uid) => *counts.entry(uid).or_insert(0usize) += 1,
            None => owner_entries += 1,
        }
    }
    let users = counts
        .into_iter()
        .map(|(history_uid, entries)| ActorCount {
            history_uid,
            entries,
        })
        .collect();
    Ok(Inventory {
        schema: "rentgen.expense.history-users/1",
        warehouse: history.initial.warehouse,
        backup_sha256,
        history_schema: history.schema,
        entries: history.entries.len(),
        owner_entries,
        users,
    })
}

impl Identities {
    pub(super) fn resolve(&self, uid: u32) -> Option<u32> {
        self.users
            .iter()
            .find(|p| p.uid == uid)
            .map(|p| p.history_uid)
    }

    pub(super) fn includes(&self, members: &[Member]) -> bool {
        members.iter().all(|m| self.resolve(m.uid).is_some())
    }

    fn check(&self, history: &History) -> Result<()> {
        let mut scopes = BTreeSet::new();
        if !(1..=64).contains(&self.users.len())
            || !self.users.windows(2).all(|p| p[0].uid < p[1].uid)
            || self.users.iter().any(|p| {
                !valid_channel_uid(p.uid)
                    || !valid_channel_uid(p.history_uid)
                    || !scopes.insert(p.history_uid)
            })
        {
            return Err(BAD_MAP);
        }
        if self.entries > history.entries.len() {
            return Err("BACKUP_MISMATCH");
        }
        // Later posts may promote the history from /1 to /2 or /3. Verify the
        // exact original backup prefix using its own schema and request IDs.
        let prefix = History {
            schema: self.history_schema.clone(),
            initial: history.initial.clone(),
            entries: history.entries[..self.entries].to_vec(),
        };
        if backup::fingerprint(&prefix)? != self.backup_sha256 {
            return Err("BACKUP_MISMATCH");
        }
        for entry in &history.entries {
            if entry
                .history_uid()?
                .is_some_and(|uid| !scopes.contains(&uid))
            {
                return Err(BAD_MAP);
            }
        }
        Ok(())
    }

    pub(super) fn verify(&self, history: &History, members: &[Member]) -> Result<()> {
        if !self.includes(members) {
            return Err(DAMAGED);
        }
        self.check(history).map_err(|_| DAMAGED)
    }
}

/// The owner supplies a reviewed mapping tied to one independently pinned
/// backup. No command arriving through the shared channel accepts this input.
pub(in crate::journal) fn bind(dir: &Path, raw: &[u8]) -> Result<Summary> {
    if raw.len() > MAX_OPERATION {
        return Err(BAD_MAP);
    }
    let mut input: Input = serde_json::from_slice(raw).map_err(|_| BAD_MAP)?;
    let value: serde_json::Value = serde_json::from_slice(raw).map_err(|_| BAD_MAP)?;
    if !valid_code(&input.warehouse)
        || serde_json::to_value(&input).map_err(|_| BAD_MAP)? != value
        || input.backup_sha256.len() != 64
        || !input
            .backup_sha256
            .bytes()
            .all(|b| matches!(b,b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(BAD_MAP);
    }
    let lock = Locked::open(dir)?;
    let history = lock.load()?;
    if history.initial.warehouse != input.warehouse {
        return Err("WAREHOUSE_MISMATCH");
    }
    input.users.sort_unstable_by_key(|user| user.uid);
    let identities = Identities {
        backup_sha256: input.backup_sha256,
        history_schema: history.schema.clone(),
        entries: history.entries.len(),
        users: input.users,
    };
    identities.check(&history)?;
    let next = Summary {
        schema: SCHEMA.into(),
        warehouse: input.warehouse,
        revision: 1,
        members: vec![],
        identities: Some(identities),
    };
    // An owner may retry after losing the bind reply. Never replace active
    // grants, change the mapping, or reset an existing policy's revision.
    if let Some(current) = load(&lock, &history)? {
        if current != next {
            return Err("STALE_ACCESS");
        }
        lock.durable()?;
        return Ok(current);
    }
    publish(&lock, &history, None, &next)?;
    Ok(next)
}
