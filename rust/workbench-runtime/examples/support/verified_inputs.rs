//! Check the exact CLI/SDK response against independently saved data.
//! Only the bounded summary can be retained in the public CI results.
use base64::{engine::general_purpose::STANDARD, Engine};
use rentgen_workbench_runtime::revision;
use serde_json::{json, Value};

pub(crate) fn replay(page: &Value, selection: &Value, replacement: Option<&[u8]>) -> Option<Value> {
    let source = &page["source"];
    let proof = &page["verification"];
    if page["profile"] != "module-identity-v1"
        || page["coverage"] != "partial"
        || page["materialization_allowed"] != false
        || page["reused"] != 0
        || page["scanned"].as_u64()? == 0
        || page["snapshot"] != selection["identity"]["snapshot"]
        || page["identity"] != selection["identity"]
        || page["module_input_id"] != selection["snapshot_input_id"]
        || page["source_set"] != selection["source_set"]
        || source["encoding"] != "base64"
        || source["ref"] != selection["source_ref"]
        || source["raw_sha256"] != selection["source_ref"]["raw_sha256"]
        || selection["draft"].is_object() != replacement.is_some()
    {
        return None;
    }
    let mut payload = STANDARD.decode(source["data"].as_str()?).ok()?;
    if payload.len() > 1024 * 1024
        || source["size_bytes"] != payload.len()
        || proof["module_bytes"] != payload.len()
    {
        return None;
    }
    if let Some(bytes) = replacement {
        payload.extend_from_slice(bytes);
    }
    let meta = json!({"selection":selection,"verification":proof});
    revision::verify_inputs(&serde_json::to_vec(&meta).ok()?, &payload).ok()
}
