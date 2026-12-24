//! Inspect a single owned Designer fixture without asking the operating
//! system to load a library or to materialize an archive member on disk.
use super::{connection, exact, failure, template, Batch, CallSite, TemplatePin};
use rentgen_input_core::{read_pair, ErrorCode};
use rentgen_platform_research::{select, MAX_BYTES, MAX_MANIFEST};
use rentgen_workbench_runtime::{
    digest,
    semantic::{hash, Capture, Failure, Result},
};
use serde_json::json;

const PAYLOAD: &str = "CommonTemplates/Delivery/Ext/Template.bin";
const ARCHIVE_LIMIT: usize = 2 * MAX_BYTES;

fn decode_error(error: ErrorCode) -> Failure {
    match error {
        ErrorCode::LimitExceeded => Failure::Limit,
        ErrorCode::DeadlineExceeded => Failure::Cancelled,
        _ => Failure::InvalidSource,
    }
}

pub(super) fn inspect(
    batch: &mut Batch,
    request: (String, String, String),
    archive_sha: String,
    callsite: CallSite,
    declaration: TemplatePin,
) -> Result<String> {
    batch.authorize()?;
    hash(&batch.snapshot)?;
    let (path, manifest_sha, binary_sha) = request;
    let expected = hash(&archive_sha)?;
    let manifest_expected = hash(&manifest_sha)?;
    hash(&binary_sha)?;
    let (layer, relative) = path.split_once('/').ok_or(Failure::InvalidQuery)?;
    if layer.is_empty() || relative != PAYLOAD {
        return Err(Failure::RefMismatch);
    }
    let inventory = batch.inventory()?;
    let payload = exact(&inventory, &path, &archive_sha, ARCHIVE_LIMIT)?;
    let hint = connection(batch, &inventory, layer, callsite)?;
    let mut owner = template(batch, &inventory, layer, declaration)?;
    if owner["source_format"] != "designer_xml" {
        return Err(Failure::RefMismatch);
    }
    batch.authorize()?;
    let deadline = batch.deadline;
    let selected = batch.with_bytes(payload, |raw| {
        if digest(raw) != expected {
            return Err(Failure::RefMismatch);
        }
        let [xml, library] = read_pair(
            raw,
            ("MANIFEST.XML", MAX_MANIFEST),
            ("delivery.so", MAX_BYTES),
            deadline,
        )
        .map_err(decode_error)?;
        if digest(&xml) != manifest_expected {
            return Err(Failure::RefMismatch);
        }
        // The single-target profile requires exactly delivery.so in the XML.
        select(&xml, &library, &binary_sha).map_err(failure)
    })?;
    batch.finish()?;
    batch.authorize()?;
    owner["payload_verified"] = json!(true);
    Ok(json!({
        "schema":1, "profile":"owned-delivery-archive-linux-x86_64",
        "project_id":batch.project, "snapshot_id":batch.snapshot,
        "archive":{"source":path,"raw_sha256":archive_sha,"bytes":payload.size,
                   "manifest_member":"MANIFEST.XML","component_member":"delivery.so"},
        "selected":selected, "template_declaration":owner, "callsite":hint,
        "runtime_observed":false, "analyzer_started":false
    })
    .to_string())
}
