//! Read-only preview of what a return to an earlier full backup would omit.
use super::*;
use rentgen_posting_core::backup_impact::{self, Comparison};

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

    let input = serde_json::to_vec(&report.scenario).map_err(|_| CORRUPT_BACKUP)?;
    backup_impact::preview(&input, base_entries)?.with_pins(
        base_pin.to_str().ok_or("INVALID_SHA256")?,
        current_pin.to_str().ok_or("INVALID_SHA256")?,
    )
}

#[cfg(test)]
mod tests;
