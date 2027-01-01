//! The independent startup witness records only relative timestamps and
//! editor events. A late file cannot qualify either member of the pair.
use super::{pairs, positive};
use serde_json::{json, Value};

pub(super) const SWITCH: &str = "visible-switch";
pub(super) const LATE_EDIT: &str = "visible-late-edit";
pub(super) const EDIT_DEADLINE_US: u64 = 1_300_000;

pub(super) fn interrupted(phase: &str) -> bool {
    matches!(phase, SWITCH | LATE_EDIT)
}

pub(super) fn failure(commit: &str, phase: &str, host: &Value) -> Value {
    let event = &host["visible"];
    let mut diagnostic = json!({"schema":1,"accepted":false,"source_commit":commit,
        "phase":phase,"reason":super::reason_label(host)});
    diagnostic["stage"] = json!(match event["stage"].as_str() {
        Some(
            name @ ("workspace" | "open-file" | "show-file" | "events" | "watching" | "opened"
            | "switch" | "edit"),
        ) => name,
        _ => "unknown",
    });
    let clock = &host["companion_clock"];
    diagnostic["companion_entry_ms"] = json!(clock["entry_ms"].as_u64().filter(|&m| m <= 155_000));
    for (key, index) in [("services_us", 5_usize), ("restore_us", 6)] {
        diagnostic[key] = json!(clock["marks_us"][index]
            .as_u64()
            .filter(|&v| v <= 155_000_000));
    }
    for key in [
        "entry_ms",
        "visible_ms",
        "opened_ms",
        "switched_ms",
        "edited_ms",
    ] {
        diagnostic[key] = json!(event[key].as_u64().filter(|&value| value <= 155_000));
    }
    if phase == LATE_EDIT {
        diagnostic["empty_ms"] = json!(event["empty_ms"].as_u64().filter(|&v| v <= 155_000));
        for key in ["trigger_us", "switched_us", "edited_us"] {
            diagnostic[key] = json!(event[key].as_u64().filter(|&v| v <= 155_000_000));
        }
    }
    for key in [
        "lost_focus",
        "layout_changed",
        "source_shown",
        "edit_failed",
    ] {
        diagnostic[key] = json!(event[key].as_bool());
    }
    diagnostic["source_layout_ms"] =
        json!(host["source_layout_ms"].as_u64().filter(|&m| m <= 2500));
    diagnostic["source_overlap_ms"] =
        json!(host["source_overlap_ms"].as_u64().filter(|&m| m <= 900));
    diagnostic
}

pub(super) fn project(phase: &str, host: &Value) -> Option<Value> {
    let event = &host["visible"];
    let clock = &host["companion_clock"];
    let marks: [u64; 8] = serde_json::from_value(clock["marks_us"].clone()).ok()?;
    let entry = clock["entry_ms"].as_u64()?;
    let start = event["entry_ms"].as_u64()?;
    let late = phase == LATE_EDIT;
    let initial = if late { "empty_ms" } else { "visible_ms" };
    let prepared = event[initial].as_u64()?;
    let opened = event["opened_ms"].as_u64()?;
    let ready = host["ready_ms"].as_u64()?;
    let source = host["source_sha256"].as_str()?;
    // Confirm the required initial state a full tick before views.initialize().
    let restore = entry.checked_add(marks[5] / 1000)?;
    let finished = entry.checked_add(marks[6] / 1000)?;
    if !marks.is_sorted()
        || marks[7] > 600_000_000
        || start == 0
        || !(start <= prepared && prepared < restore && restore <= opened && opened <= ready)
        || opened > finished.checked_add(1)?
        || event["lost_focus"] != false
        || event["layout_changed"] != false
        || event.get("edit_failed").is_some()
        || source.len() != 64
        || !source.bytes().all(|b| b.is_ascii_hexdigit())
        || event["source_sha256"] != source
    {
        return None;
    }
    let mut result = json!({"entry_ms":start,"prepare_ms":prepared-start,
        "restore_start_ms":restore,"opened_ms":opened,"stable_until_open":true,
        "focus_retained":true});
    result[initial] = json!(prepared);
    if interrupted(phase) {
        let switched = event["switched_ms"].as_u64()?;
        let edited = event["edited_ms"].as_u64()?;
        let interruption = match host["interruption"].as_str()? {
            reason @ ("deferred" | "WORKBENCH_FOCUS_ELSEWHERE" | "WORKBENCH_SHOW_UNCONFIRMED") => {
                reason
            }
            _ => return None,
        };
        if event["source_shown"] != false
            || event["disk_unchanged"] != true
            || !(opened <= switched && switched <= edited && edited < finished && finished <= ready)
            // Only the fixture digest belongs to both observations. A
            // deferred show never has a completed activation or recheck.
            || host.as_object()?.keys().any(|key| key.starts_with("source_") && key != "source_sha256")
            || host.get("recheck_us").is_some()
            || clock.get("initial_read_us").is_some()
        {
            return None;
        }
        result["interruption"] = json!(interruption);
        result["switched_ms"] = json!(switched);
        result["edited_ms"] = json!(edited);
        result["restore_end_ms"] = json!(finished);
        result["disk_unchanged"] = json!(true);
        if late {
            // Wall time bounds the restore itself. The witness and the separate
            // publication probe both time the late action from the real open.
            let trigger = event["trigger_us"].as_u64()?;
            let switch_us = event["switched_us"].as_u64()?;
            let edit_us = event["edited_us"].as_u64()?;
            if event.get("visible_ms").is_some()
                || event["empty_until_trigger"] != true
                || event["reversed_selection_retained"] != true
                || interruption == "deferred"
                || switched - opened < 1100
                || edited - opened > EDIT_DEADLINE_US / 1000
                || !(1_100_000 < trigger
                    && trigger <= switch_us
                    && switch_us <= edit_us
                    && edit_us < EDIT_DEADLINE_US)
            {
                return None;
            }
            result["source_shown"] = json!(false);
            result["empty_until_trigger"] = json!(true);
            result["reversed_selection_retained"] = json!(true);
            result["trigger_us"] = json!(trigger);
            result["switched_us"] = json!(switch_us);
            result["edited_us"] = json!(edit_us);
        }
    } else {
        if pairs::before(phase).is_none()
            || event["source_shown"] != true
            || opened
                < entry
                    .checked_add(marks[5].checked_add(clock["initial_read_us"].as_u64()?)? / 1000)?
            || event.get("switched_ms").is_some()
            || event.get("edited_ms").is_some()
            || host.get("interruption").is_some()
            || host["source_layout_ms"] != 1100
            || !positive(&host["source_overlap_ms"])
            || host["source_reload"]["start"]["open"] != 1
        {
            return None;
        }
    }
    Some(result)
}
