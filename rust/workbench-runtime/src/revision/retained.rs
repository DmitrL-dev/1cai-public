//! Compare saved bytes against a freshly observed project head. Changing a
//! snapshot or saving another draft always changes provenance. Neither alone
//! proves a byte change. Descriptors are part of the other files as well.
use super::{
    assessment, snapshot_input_id, Head, Result, Selection, Source, SourceSet, INVALID, MISMATCH,
};
use crate::module_identity::Binding;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Latest {
    head: Head,
    source_ref: Source,
    identity: Binding,
    snapshot_input_id: String,
    source_set: SourceSet,
}

/// Only the selected side may carry a draft or editor state. The calling
/// adapter must obtain both rows from Core and re-read the head before display.
pub fn compare_inputs(selection: &[u8], latest: &[u8]) -> Result<Value> {
    if selection.len() > 32768 || latest.len() > 32768 {
        return Err(INVALID);
    }
    let selected: Selection = serde_json::from_slice(selection).map_err(|_| INVALID)?;
    let Latest {
        head,
        source_ref,
        identity,
        snapshot_input_id: key,
        source_set,
    } = serde_json::from_slice(latest).map_err(|_| INVALID)?;
    let base = selected.identity.as_ref().ok_or(INVALID)?;
    let set = selected.source_set.as_ref().ok_or(INVALID)?;
    let saved = assessment(&selected, None)?;
    if !head.matches(&base.project_id, &identity.snapshot)
        || !source_ref.matches(&identity)
        || !source_ref.belongs_to(&head.snapshot)
        || base.path != identity.path
        || key != snapshot_input_id(&identity)?
    {
        return Err(MISMATCH);
    }
    let latest_id = source_set.build_id(&key, &key)?;
    let same_snapshot = base.snapshot == identity.snapshot;
    let module_matches = selected.saved()? == identity.sha256;
    let object_matches = base.object.uuid == identity.object.uuid
        && base.owner.as_ref().map(|o| &o.uuid) == identity.owner.as_ref().map(|o| &o.uuid);
    let descriptors_match = base.source_format == identity.source_format
        && base.encoding == identity.encoding
        && base.object == identity.object
        && base.owner == identity.owner;
    let other_files_match = set.other_sha256 == source_set.other_sha256;
    if (same_snapshot && set.source_set_id != source_set.source_set_id)
        || (other_files_match
            && (!descriptors_match
                || set.layers != source_set.layers
                || set.files != source_set.files
                || set.other_bytes != source_set.other_bytes))
    {
        return Err(MISMATCH);
    }
    Ok(json!({
        "schema":1, "scope":"retained-input-comparison-v1", "head":head,
        "selected_snapshot":base.snapshot, "same_snapshot":same_snapshot,
        "origin":saved["origin"], "revision":saved["revision"], "editor":saved["editor"],
        "save_unresolved":selected.working.is_some_and(|w| w.save_unresolved),
        "saved_sha256":saved["saved_sha256"], "head_sha256":identity.sha256,
        "selected_inputs_id":saved["build_inputs_id"], "head_inputs_id":latest_id,
        "selected_files":set.files, "head_files":source_set.files,
        "module_matches":module_matches, "object_matches":object_matches,
        "descriptors_match":descriptors_match, "other_files_match":other_files_match,
        "inputs_match":module_matches && descriptors_match && other_files_match,
        "live_verified":false, "write_allowed":false
    }))
}
