//! Compare saved bytes against a freshly observed project head. Changing a
//! snapshot or saving another draft always changes provenance. Neither alone
//! proves a byte change. Descriptors are part of the other files as well.
use super::{
    assessment, snapshot_input_id, Head, Result, Selection, Source, SourceSet, INVALID, MISMATCH,
};
use crate::module_identity::Binding;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// A completed read of one retained source set. This describes bytes
/// observed during that request only. It cannot grant access or certify
/// the inputs of an external builder.
#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Verification {
    schema: u8,
    scope: String,
    source_set_id: String,
    files: usize,
    bytes: u64,
    module_bytes: u64,
    write_allowed: bool,
    live_verified: bool,
}

impl SourceSet {
    pub(crate) fn verification(&self, size: usize) -> Result<Verification> {
        let module_bytes = u64::try_from(size).map_err(|_| INVALID)?;
        if module_bytes > 16 * 1024 * 1024 {
            return Err(INVALID);
        }
        Ok(Verification {
            schema: 1,
            scope: "verified-retained-sources-v1".into(),
            source_set_id: self.source_set_id.clone(),
            files: self.files,
            bytes: self.other_bytes.checked_add(module_bytes).ok_or(INVALID)?,
            module_bytes,
            write_allowed: false,
            live_verified: false,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    selection: Selection,
    verification: Verification,
}

/// Bind the response of a fresh authorized read to the actual original
/// bytes and optional saved replacement. The working editor is status
/// only. The payload carries the original followed by the replacement,
/// preserving the BOM and line endings of both versions.
pub fn verify_inputs(header: &[u8], payload: &[u8]) -> Result<Value> {
    const LIMIT: usize = 1024 * 1024;
    if header.len() > 32768 || payload.len() > 2 * LIMIT {
        return Err(INVALID);
    }
    let Read {
        selection,
        verification,
    } = serde_json::from_slice(header).map_err(|_| INVALID)?;
    let set = selection.source_set.as_ref().ok_or(INVALID)?;
    let saved = assessment(&selection, None)?;
    let size = verified_module(&selection, &verification, payload)?.len();
    Ok(json!({
        "schema":1, "scope":"retained-input-verification-v1", "verification":verification,
        "selected_snapshot":selection.source_ref.snapshot.snapshot_id,
        "origin":saved["origin"], "revision":saved["revision"], "editor":saved["editor"],
        "save_unresolved":selection.working.is_some_and(|w| w.save_unresolved),
        "saved_sha256":saved["saved_sha256"], "saved_bytes":set.other_bytes+size as u64,
        "module_input_id":saved["module_input_id"], "build_inputs_id":saved["build_inputs_id"],
        "live_verified":false, "write_allowed":false
    }))
}

pub(super) fn verified_module<'a>(
    selection: &Selection,
    verification: &Verification,
    payload: &'a [u8],
) -> Result<&'a [u8]> {
    const LIMIT: usize = 1024 * 1024;
    let set = selection.source_set.as_ref().ok_or(INVALID)?;
    let module_size = usize::try_from(verification.module_bytes).map_err(|_| INVALID)?;
    let (original, replacement) = payload.split_at_checked(module_size).ok_or(INVALID)?;
    if original.len() > LIMIT
        || replacement.len() > LIMIT
        || selection.draft.is_none() && !replacement.is_empty()
    {
        return Err(INVALID);
    }
    if *verification != set.verification(original.len())?
        || format!("{:x}", Sha256::digest(original)) != selection.source_ref.raw_sha256
    {
        return Err(MISMATCH);
    }
    if let Some(draft) = &selection.draft {
        if format!("{:x}", Sha256::digest(replacement)) != draft.sha256 {
            return Err(MISMATCH);
        }
        Ok(replacement)
    } else {
        Ok(original)
    }
}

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
