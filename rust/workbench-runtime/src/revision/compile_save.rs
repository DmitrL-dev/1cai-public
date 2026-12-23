//! The same binding is checked before dispatch, during Companion recovery
//! and on retained input inspection. It records a local request, not an
//! attestation that a compiler, database or running process used the text.
use super::{hash, id, uuid, Source};
use serde_json::{json, Value};

pub(crate) const PROFILE: &str = "native-compile-v2";

pub(crate) fn saved_draft(run: &str, project: &str, exe: &str, receipt: &Value) -> Option<Value> {
    let source: Source = serde_json::from_value(receipt["source_ref"].clone()).ok()?;
    let draft = receipt["draft_id"].as_str()?;
    let revision = receipt["revision"].as_u64()?;
    let operation = receipt["operation_id"].as_str()?;
    let content = receipt["proposal_content_id"].as_str()?;
    if !uuid(run)
        || !uuid(draft)
        || !uuid(operation)
        || !hash(exe)
        || !hash(content)
        || !(1..=9_007_199_254_740_991).contains(&revision)
        || receipt["project_id"] != project
        || receipt["action"] != "draft.saved"
        || receipt["outcome"] != "committed"
        || receipt["status"] != "active"
        || source.snapshot.project_id != project
        || !source.belongs_to(&source.snapshot)
        || !source.relative_path.ends_with(".bsl")
    {
        return None;
    }
    let key = id(&json!({
        "schema":1,"kind":"rentgen.saved-compile-request",
        "project_id":project,"run_id":run,"platform_executable_sha256":exe,
        "draft_id":draft,"revision":revision,"operation_id":operation,
        "source_ref":receipt["source_ref"],"proposal_content_id":content
    }))
    .ok()?;
    Some(json!({"schema":1,"draft_id":draft,"revision":revision,
        "operation_id":operation,"binding_id":key}))
}
