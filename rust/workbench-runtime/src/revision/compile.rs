//! Read-only binding of a retained Designer comparison to a saved proposal.
//! A v1 request pins proposal content. A v2 request pins the exact save too.
//! A check of these inputs is neither a build nor evidence of application.
use super::{compile_save, draft_input_id, hash, id, uuid, Draft, Source};
use crate::{
    digest,
    semantic::{self, check, hex, identity, Capture, Entry, Failure, Result},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use serde_json::{json, Value};
use std::path::Path;

const DOCUMENT: usize = 1536 * 1024;
const MODULE: usize = 1024 * 1024;
const INVENTORY: usize = 256 * 1024 * 1024;

pub struct Check<'a> {
    pub project: &'a str,
    pub snapshot: &'a str,
    pub draft: &'a str,
    pub revision: u64,
    pub run: &'a str,
    pub executable_sha256: &'a str,
    /// Layer id, kind and format from the pinned snapshot catalogue.
    pub layers: &'a [(String, String, String)],
}

fn require(condition: bool) -> Result<()> {
    condition.then_some(()).ok_or(Failure::RefMismatch)
}

fn canonical(bytes: &[u8], limit: usize) -> Result<Value> {
    if bytes.len() > limit {
        return Err(Failure::Limit);
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|_| Failure::InvalidSource)?;
    require(
        value.is_object()
            && serde_json::to_vec(&value).map_err(|_| Failure::InvalidSource)? == bytes,
    )?;
    Ok(value)
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key].as_str().ok_or(Failure::InvalidSource)
}

/// Upgrade the Core-created input only when the authorized receipt matches
/// the caller's independent selection and the parsed proposal.
pub fn bind_launch(
    project: &str,
    snapshot: &str,
    run: &str,
    selected: (&str, u64, &str),
    receipt: &[u8],
    input: &[u8],
) -> Result<Value> {
    let receipt = canonical(receipt, 32768)?;
    let mut input = canonical(input, 65536)?;
    let executable = text(&input, "platform_executable_sha256")?;
    require(
        receipt["draft_id"] == selected.0
            && receipt["revision"] == selected.1
            && receipt["operation_id"] == selected.2
            && receipt["source_ref"]["snapshot"]["snapshot_id"] == snapshot
            && input["source_ref"] == receipt["source_ref"]
            && input["proposal_content_id"] == receipt["proposal_content_id"]
            && input["profile"] == "native-compile-v1"
            && input.as_object().is_some_and(|o| o.len() == 5)
            && !text(&input, "platform_executable")?.is_empty(),
    )?;
    let ticket = compile_save::saved_draft(run, project, executable, &receipt)
        .ok_or(Failure::RefMismatch)?;
    input["profile"] = compile_save::PROFILE.into();
    input["saved_draft"] = ticket;
    Ok(input)
}

fn sealed(mut value: Value, key: &str) -> Result<(Value, String)> {
    let claim = value
        .as_object_mut()
        .and_then(|o| o.remove(key))
        .ok_or(Failure::InvalidSource)?;
    let expected = id(&value).map_err(|_| Failure::InvalidSource)?;
    require(claim == expected)?;
    Ok((value, expected))
}

// Keep declaration order identical to Core's compact, sorted UTF-8 JSON.
// Both lists preserve the exact same order. One slot is substituted.
#[derive(Serialize)]
struct Row<'a> {
    path: &'a str,
    sha256: String,
    size: usize,
}

struct Lists {
    baseline: Vec<u8>,
    candidate: Vec<u8>,
    original: usize,
    bytes: usize,
}

fn inventories(
    entries: &[Entry],
    target: &Source,
    replacement: &str,
    size: usize,
) -> Result<Lists> {
    let mut rows = Vec::with_capacity(entries.len());
    let mut index = None;
    let mut bytes = 0usize;
    let mut config = false;
    for entry in entries {
        let (layer, path) = entry.path.split_once('/').ok_or(Failure::InvalidSource)?;
        require(layer == target.layer_id)?;
        config |= path == "Configuration.xml";
        if path == target.relative_path {
            require(index.replace(rows.len()).is_none() && hex(entry.sha) == target.raw_sha256)?;
        }
        bytes = bytes.checked_add(entry.size).ok_or(Failure::Limit)?;
        if entry.size > 64 * 1024 * 1024 || bytes > INVENTORY {
            return Err(Failure::Limit);
        }
        rows.push(Row {
            path,
            sha256: hex(entry.sha),
            size: entry.size,
        });
    }
    require(config)?;
    let slot = index.ok_or(Failure::SourceNotFound)?;
    let original = rows[slot].size;
    if original > MODULE || size > MODULE || bytes - original + size > INVENTORY {
        return Err(Failure::Limit);
    }
    let baseline = serde_json::to_vec(&rows).map_err(|_| Failure::InvalidSource)?;
    rows[slot].sha256 = replacement.to_owned();
    rows[slot].size = size;
    let candidate = serde_json::to_vec(&rows).map_err(|_| Failure::InvalidSource)?;
    Ok(Lists {
        baseline,
        candidate,
        original,
        bytes,
    })
}

impl Check<'_> {
    /// All documents must come from the authorized Core reader. The host
    /// reopens both retained trees, pins their bytes, checks the compiler
    /// steps, logs and roundtrips, and rereads the run under the same pin.
    /// This function returns no paths, logs, native executable or source text.
    pub fn verify(
        &self,
        source: &mut impl Capture,
        receipt: &[u8],
        proposal: &[u8],
        record: &[u8],
        inspect: impl FnOnce(&[u8], &[u8]) -> Result<String>,
    ) -> Result<Value> {
        self.verify_save(source, receipt, proposal, record, None, inspect)
    }

    /// A caller with an exact save intent must reject a content-only record,
    /// even if both versions of the selected proposal contain identical bytes.
    pub fn verify_save(
        &self,
        source: &mut impl Capture,
        receipt: &[u8],
        proposal: &[u8],
        record: &[u8],
        expected_save: Option<&str>,
        inspect: impl FnOnce(&[u8], &[u8]) -> Result<String>,
    ) -> Result<Value> {
        check(source)?;
        source.authorize()?;
        let [(layer, kind, format)] = self.layers else {
            return Err(Failure::InvalidQuery);
        };
        require(
            kind == "base"
                && format == "designer_xml"
                && uuid(self.run)
                && hash(self.executable_sha256),
        )?;
        let receipt = canonical(receipt, 32768)?;
        let (proposal, content) = sealed(canonical(proposal, DOCUMENT)?, "content_id")?;
        let target: Source = serde_json::from_value(receipt["source_ref"].clone())
            .map_err(|_| Failure::InvalidSource)?;
        require(
            receipt["project_id"] == self.project
                && receipt["draft_id"] == self.draft
                && receipt["revision"] == self.revision
                && receipt["status"] == "active"
                && receipt["outcome"] == "committed"
                && receipt["action"] == "draft.saved"
                && receipt["proposal_content_id"] == content
                && target.layer_id == *layer
                && target.belongs_to(&target.snapshot)
                && target.snapshot.matches(self.project, self.snapshot)
                && target.relative_path.ends_with(".bsl")
                && proposal["domain"] == "rentgen.source-proposal"
                && proposal["schema_version"] == 1
                && proposal["source_ref"] == receipt["source_ref"]
                && proposal["original"]["raw_sha256"] == target.raw_sha256,
        )?;
        let replacement = &proposal["replacement"];
        let raw = STANDARD
            .decode(text(replacement, "base64")?)
            .map_err(|_| Failure::InvalidSource)?;
        let draft = Draft {
            draft_id: self.draft.to_owned(),
            revision: self.revision,
            operation_id: text(&receipt, "operation_id")?.to_owned(),
            sha256: hex(digest(&raw)),
        };
        require(
            draft.digest().is_ok()
                && raw.len() <= MODULE
                && replacement["size_bytes"] == raw.len()
                && replacement["raw_sha256"] == draft.sha256,
        )?;
        let size = raw.len();
        drop(raw);
        let record = canonical(record, 2 * DOCUMENT)?;
        let request = &record["request"];
        let binding = &request["input"];
        let (report, report_id) = sealed(record["report"].clone(), "report_sha256")?;
        require(
            record["status"] == "completed"
                && record["run_id"] == self.run
                && request["schema"] == 1
                && request["project_id"] == self.project
                && request["run_id"] == self.run
                && report["schema"] == 1
                && report["run_id"] == self.run
                && report["evidence"] == "local_unattested"
                && report["runtime_dependencies"] == "not_fully_pinned"
                && report["tests"] == json!({"status":"not_run"})
                && report["apply"] == json!({"status":"unavailable"})
                && report["candidate_sha256"] == draft.sha256,
        )?;
        for input in [binding, &report] {
            require(
                input["platform_executable_sha256"] == self.executable_sha256
                    && input["proposal_content_id"] == content
                    && input["source_ref"] == receipt["source_ref"],
            )?;
        }
        let ticket = match text(binding, "profile")? {
            "native-compile-v1" => {
                require(
                    expected_save.is_none()
                        && binding.get("saved_draft").is_none()
                        && report.get("saved_draft").is_none(),
                )?;
                None
            }
            compile_save::PROFILE => {
                let ticket = compile_save::saved_draft(
                    self.run,
                    self.project,
                    self.executable_sha256,
                    &receipt,
                )
                .ok_or(Failure::RefMismatch)?;
                require(
                    binding["saved_draft"] == ticket
                        && report["saved_draft"] == ticket
                        && expected_save.is_none_or(|save| save == draft.operation_id),
                )?;
                Some(ticket)
            }
            _ => return Err(Failure::RefMismatch),
        };
        let path = format!("{layer}/{}", target.relative_path);
        let selected = identity::Request {
            project: self.project,
            snapshot: semantic::hash(self.snapshot)?,
            path: &path,
            layers: &[(layer.clone(), format.clone())],
            // This mode never opens an index.
            cache: Path::new(""),
            scope: [0; 32],
        };
        let (page, lists) = selected.verify_and_project(source, |entries| {
            inventories(entries, &target, &draft.sha256, size)
        })?;
        require(
            page.verification.is_some()
                && target.matches(&page.identity)
                && proposal["original"]["size_bytes"] == lists.original
                && report["baseline_input_sha256"] == hex(digest(&lists.baseline))
                && report["candidate_input_sha256"] == hex(digest(&lists.candidate)),
        )?;
        let module = draft_input_id(&page.module_input_id, &draft, &content)
            .map_err(|_| Failure::InvalidSource)?;
        let inputs = page
            .source_set
            .build_id(&page.module_input_id, &module)
            .map_err(|_| Failure::InvalidSource)?;
        let baseline = text(&report["analysis"]["baseline"], "status")?;
        let candidate = text(&report["analysis"]["candidate"], "status")?;
        require(
            [baseline, candidate]
                .iter()
                .all(|s| matches!(*s, "passed" | "diagnostics_present")),
        )?;
        let expected = if baseline == "passed" && candidate == "passed" {
            "passed"
        } else {
            "diagnostics"
        };
        check(source)?;
        let status = inspect(&lists.baseline, &lists.candidate)?;
        check(source)?;
        source.authorize()?;
        require(status == expected)?;
        let mut answer = json!({
            "schema":1, "scope":"retained-compile-inputs-v1",
            "project_id":self.project,"snapshot_id":self.snapshot,
            "run_id":self.run, "platform_executable_sha256":self.executable_sha256,
            "report_sha256":report_id,"source_set_id":page.source_set.source_set_id,
            "draft_id":draft.draft_id,"revision":draft.revision,"operation_id":draft.operation_id,
            "proposal_content_id":content, "candidate_sha256":draft.sha256, "module_input_id":module,
            "build_inputs_id":inputs, "files":page.source_set.files,
            "baseline_bytes":lists.bytes, "candidate_bytes":lists.bytes - lists.original + size,
            "baseline_input_sha256":report["baseline_input_sha256"],
            "candidate_input_sha256":report["candidate_input_sha256"],
            "baseline":baseline, "candidate":candidate, "status":status,
            "draft_binding":"proposal_content_only", "evidence":"local_unattested",
            "runtime_dependencies":"not_fully_pinned", "tests":"not_run",
            "build":"unobserved", "database":"unobserved", "live_verified":false, "write_allowed":false
        });
        if let Some(ticket) = ticket {
            answer["draft_binding"] = "saved_operation".into();
            answer["binding_id"] = ticket["binding_id"].clone();
        }
        Ok(answer)
    }
}
