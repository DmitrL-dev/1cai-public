//! Read-only preview of what a return to an earlier full backup would omit.
use super::*;
use rentgen_posting_core::register;

#[derive(Debug, Serialize)]
pub(in crate::journal) struct Comparison {
    schema: &'static str,
    warehouse: String,
    base_sha256: String,
    current_sha256: String,
    base_entries: usize,
    current_entries: usize,
    status: &'static str,
    missing: Vec<Missing>,
    register: Option<register::Register>,
}

#[derive(Debug, Serialize)]
struct Missing {
    step: usize,
    document: String,
    op: String,
    revision: u32,
    status: String,
    posted: bool,
}

pub(in crate::journal) fn inspect(
    base: &Path,
    base_pin: &OsStr,
    current: &Path,
    current_pin: &OsStr,
) -> Result<Comparison> {
    let (base, base_report) = verified(base, base_pin)?;
    let (current, report) = verified(current, current_pin)?;
    let base_entries = base.entries.len();
    let current_entries = current.entries.len();
    // A first peer request upgrades the schema. The opening stock and all
    // earlier operations, including rejected requests and their IDs, must match.
    let common = base_entries.min(current_entries);
    let same_start =
        base.initial == current.initial && base.entries[..common] == current.entries[..common];
    // Unrelated histories have no shared boundary. Still validate every pair
    // before classifying them, without splitting a pair at an unrelated length.
    let split = if same_start { common } else { 0 };
    delta::check_pairs(&base, &base_report, split).map_err(|_| CORRUPT_BACKUP)?;
    delta::check_pairs(&current, &report, split).map_err(|_| CORRUPT_BACKUP)?;
    if !same_start {
        return Err("BACKUP_DIVERGED");
    }
    if current_entries < base_entries {
        return Err("BACKUP_REVERSED");
    }

    let (status, register) = if current_entries == base_entries {
        ("identical", None)
    } else {
        // Replay the whole scenario so reversals can point before the boundary.
        let input = serde_json::to_vec(&report.scenario).map_err(|_| CORRUPT_BACKUP)?;
        let window = register::query(&input, base_entries, current_entries)?;
        ("extended", Some(window))
    };
    let missing = report
        .trace
        .steps
        .into_iter()
        .enumerate()
        .skip(base_entries)
        .map(|(index, step)| Missing {
            step: index + 1,
            document: step.document,
            op: step.op,
            revision: step.revision,
            status: step.status,
            posted: step.posted,
        })
        .collect();
    Ok(Comparison {
        schema: "rentgen.expense.backup-comparison/1",
        warehouse: current.initial.warehouse,
        base_sha256: base_pin.to_str().ok_or("INVALID_SHA256")?.into(),
        current_sha256: current_pin.to_str().ok_or("INVALID_SHA256")?.into(),
        base_entries,
        current_entries,
        status,
        missing,
        register,
    })
}

#[cfg(test)]
mod tests;
