//! Extend one independently pinned full backup with a nonempty suffix.
//! The reconstructed full backup must match before any directory is created.
use super::*;

const DELTA: &str = "rentgen.expense.delta/1";
const DAMAGED: &str = "CORRUPT_DELTA";
const WRONG_BASE: &str = "BASE_MISMATCH";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Delta {
    schema: String,
    base_sha256: String,
    final_sha256: String,
    warehouse: String,
    base_entries: usize,
    history_schema: String,
    tail: Vec<Operation>,
}

#[derive(Serialize)]
pub(in crate::journal) struct SummaryDelta {
    schema: &'static str,
    sha256: String,
    bytes: usize,
    base_sha256: String,
    final_sha256: String,
    warehouse: String,
    base_entries: usize,
    added_entries: usize,
    entries: usize,
}

impl Delta {
    fn bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = serde_json::to_vec(self).map_err(|_| DAMAGED)?;
        bytes.push(b'\n');
        if bytes.len() as u64 > MAX_BYTES {
            return Err(DAMAGED);
        }
        Ok(bytes)
    }
}

// History::report has already validated request keys, revisions and the wire
// schema. Only peer IDs reserve -C/-P for an atomic correction. Owner IDs
// with those suffixes can also be independent, ordinary operations.
pub(super) fn check_pairs(history: &History, report: &Report, split: usize) -> Result<()> {
    let mut rows = history.entries.iter().zip(&report.trace.steps).enumerate();
    while let Some((_, (entry, step))) = rows.next() {
        let Some((_, local)) = entry.request_id.split_once(':') else {
            continue;
        };
        if local.ends_with("-P") {
            return Err(DAMAGED);
        }
        let Some(id) = entry.request_id.strip_suffix("-C") else {
            continue;
        };
        let (index, (post, next)) = rows.next().ok_or(DAMAGED)?;
        if index == split
            || local == "-C"
            || id.ends_with("-C")
            || id.ends_with("-P")
            || history.entries.iter().any(|op| op.request_id == id)
            || post.request_id.strip_suffix("-P") != Some(id)
            || step.op != "cancel"
            || next.op != "post"
            || step.document != next.document
            || step.status != "OK"
            || next.status != "OK"
        {
            return Err(DAMAGED);
        }
    }
    Ok(())
}

pub(in crate::journal) fn create(
    dir: &Path,
    base: &Path,
    base_sha: &OsStr,
    out: &Path,
) -> Result<SummaryDelta> {
    let (saved, _) = verified(base, base_sha)?;
    let lock = Locked::open(dir)?;
    let mut history = lock.load()?;
    let report = history.report()?;
    // Compare request IDs and exact commands, including rejected ones. The
    // first authenticated peer may have changed only the history version.
    if history.initial != saved.initial || !history.entries.starts_with(&saved.entries) {
        return Err(WRONG_BASE);
    }
    let base_entries = saved.entries.len();
    let entries = history.entries.len();
    check_pairs(&history, &report, base_entries)?;
    if entries == base_entries {
        return Err("DELTA_EMPTY");
    }
    let delta = Delta {
        schema: DELTA.into(),
        base_sha256: base_sha.to_str().ok_or("INVALID_SHA256")?.into(),
        final_sha256: digest(&encode(&history, Some(SCHEMA))?),
        warehouse: history.initial.warehouse,
        base_entries,
        history_schema: history.schema,
        tail: history.entries.split_off(base_entries),
    };
    let bytes = delta.bytes()?;
    publish(out, &bytes)?;
    Ok(SummaryDelta {
        schema: "rentgen.expense.delta-receipt/1",
        sha256: digest(&bytes),
        bytes: bytes.len(),
        base_sha256: delta.base_sha256,
        final_sha256: delta.final_sha256,
        warehouse: delta.warehouse,
        base_entries,
        added_entries: delta.tail.len(),
        entries,
    })
}

pub(in crate::journal) fn restore(
    dir: &Path,
    base: &Path,
    base_sha: &OsStr,
    path: &Path,
    delta_sha: &OsStr,
) -> Result<Report> {
    let (mut history, _) = verified(base, base_sha)?;
    let bytes = pinned_bytes(path, delta_sha, DAMAGED, "DELTA_MISMATCH")?;
    let delta: Delta = serde_json::from_slice(&bytes).map_err(|_| DAMAGED)?;
    if delta.schema != DELTA
        || delta.tail.is_empty()
        || delta.base_sha256.len() != 64
        || !delta
            .base_sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        || delta.bytes()? != bytes
    {
        return Err(DAMAGED);
    }
    if delta.base_sha256.as_bytes() != base_sha.as_bytes() {
        return Err(WRONG_BASE);
    }
    if delta.warehouse != history.initial.warehouse || delta.base_entries != history.entries.len() {
        return Err(DAMAGED);
    }
    history.schema = delta.history_schema;
    history.entries.extend(delta.tail);
    let report = history.report().map_err(|_| DAMAGED)?;
    check_pairs(&history, &report, delta.base_entries)?;
    if digest(&encode(&history, Some(SCHEMA)).map_err(|_| DAMAGED)?) != delta.final_sha256 {
        return Err(DAMAGED);
    }
    init(dir, history)?;
    Ok(report)
}

#[cfg(test)]
mod tests;
