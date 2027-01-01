//! Read-only comparison of a Core revision, a build and an apply receipt.
//! No clock, filesystem, database or authority to perform a transition.
//! The caller supplies a freshly authorized source/draft and independently
//! pinned observations. Consistency never implies a live running session.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

mod breakpoint;
pub use breakpoint::compare_breakpoints;
mod discard;
pub use discard::discard_plan;
#[cfg(not(target_arch = "wasm32"))]
pub mod compile;
pub(crate) mod compile_save;
mod retained;
pub use retained::{compare_inputs, verify_inputs, Verification};

const INVALID: &str = "WORKBENCH_STATE_INVALID";
const MISMATCH: &str = "WORKBENCH_BINDING_MISMATCH";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    project_id: String,
    snapshot_id: String,
    manifest_hash: String,
}
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Head {
    pub(crate) snapshot: Snapshot,
    pub(crate) project_id: String,
    revision: u64,
    source_revision: u64,
}

impl Head {
    pub(crate) fn matches(&self, project: &str, snapshot: &str) -> bool {
        let valid = 1..=9_007_199_254_740_991;
        self.project_id == project
            && self.snapshot.matches(project, snapshot)
            && valid.contains(&self.revision)
            && valid.contains(&self.source_revision)
    }
}
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Source {
    snapshot: Snapshot,
    layer_id: String,
    relative_path: String,
    raw_sha256: String,
}
#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Draft {
    draft_id: String,
    revision: u64,
    operation_id: String,
    sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Working {
    dirty: bool,
    save_unresolved: bool,
    disk_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    source_ref: Source,
    identity: Option<crate::module_identity::Binding>,
    snapshot_input_id: Option<String>,
    source_set: Option<SourceSet>,
    draft: Option<Draft>,
    proposal_content_id: Option<String>,
    working: Option<Working>,
    expected_database_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceState {
    project_id: String,
    snapshot_id: String,
    layer: String,
    relative_path: String,
    object_uuid: String,
    saved_sha256: String,
    buffer_sha256: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Check {
    status: String,
    sha256: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Artifact {
    schema: u8,
    operation_id: String,
    project_id: String,
    snapshot_id: String,
    layer: String,
    relative_path: String,
    object_uuid: String,
    source_sha256: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "required_id"
    )]
    module_input_id: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "required_id"
    )]
    build_inputs_id: Option<String>,
    artifact_sha256: String,
    backend: String,
    check: Check,
    artifact_id: String,
    transition: String,
    transition_id: String,
}

// An absent field means a legacy receipt. Explicit null must not become
// equivalent to absence when rebuilding the bytes used for transition_id.
fn required_id<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Readback {
    artifact_id: String,
    confirmed: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Applied {
    schema: u8,
    operation_id: String,
    database_id: String,
    artifact_sha256: String,
    artifact_id: String,
    source_sha256: String,
    running_revision: String,
    transition: String,
    readback: Readback,
    transition_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observations {
    schema: u8,
    source_format: String,
    source: SourceState,
    artifact: Option<Artifact>,
    applied: Option<Applied>,
}

pub(crate) fn hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(lower_hex)
}
fn lower_hex(b: u8) -> bool {
    b.is_ascii_digit() || matches!(b, b'a'..=b'f')
}
pub(crate) fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                lower_hex(b)
            }
        })
}
fn bounded(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 1024 && !s.chars().any(char::is_control)
}
fn location(layer: &str, path: &str) -> bool {
    layer.starts_with(|c: char| c.is_ascii_lowercase())
        && layer.len() <= 64
        && layer
            .bytes()
            .all(|b| matches!(b,b'a'..=b'z'|b'0'..=b'9'|b'_'|b'-'))
        && bounded(path)
        && !path.contains(['<', '>', ':', '"', '\\', '|', '?', '*'])
        && path.split('/').all(|part| {
            let device = part.split('.').next().unwrap_or_default().to_uppercase();
            let reserved = device
                .strip_prefix("COM")
                .or_else(|| device.strip_prefix("LPT"))
                .is_some_and(|i| {
                    i.chars().count() == 1
                        && i.contains(['1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³'])
                });
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !reserved
                && !matches!(
                    device.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
        })
}

// Core hashes sorted, compact UTF-8 JSON without ASCII escaping. serde_json
// maps use sorted keys in this locked build. No mixed number types in v1.
fn id(fields: &Value) -> Result<String> {
    let raw = serde_json::to_vec(fields).map_err(|_| INVALID)?;
    Ok(format!("{:x}", Sha256::digest(raw)))
}

// Only immutable, checked fields. Never include the registry path, cache
// counters or the editor's working copy in the portable input identity.
pub(crate) fn snapshot_input_id(identity: &crate::module_identity::Binding) -> Result<String> {
    id(&json!({"kind":"rentgen.snapshot-module","schema":1,"identity":identity}))
}

pub(crate) fn draft_input_id(snapshot: &str, draft: &Draft, proposal: &str) -> Result<String> {
    id(&json!({
        "schema":1, "kind":"rentgen.draft-module", "snapshot_input_id":snapshot,
        "draft":draft, "proposal_content_id":proposal,
    }))
}

/// Projection of the retained inventory. The selected slot has its own
/// binding so one draft can replace its bytes without rehashing its peers.
/// Does not attest a compiler, platform, filesystem tree or running session.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSet {
    schema: u8,
    scope: String,
    layers: usize,
    files: usize,
    other_bytes: u64,
    other_sha256: String,
    snapshot_input_id: String,
    source_set_id: String,
}

impl SourceSet {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn create(
        snapshot_input_id: String,
        layers: usize,
        files: usize,
        other_bytes: u64,
        other_sha256: String,
    ) -> Result<Self> {
        let mut value = Self {
            schema: 1,
            scope: "retained-sources-v1".into(),
            layers,
            files,
            other_bytes,
            other_sha256,
            snapshot_input_id,
            source_set_id: String::new(),
        };
        value.source_set_id = value.digest()?;
        Ok(value)
    }

    fn digest(&self) -> Result<String> {
        if self.schema != 1
            || self.scope != "retained-sources-v1"
            || !(1..=64).contains(&self.layers)
            || !(2..=20_000).contains(&self.files)
            || self.other_bytes > (self.files as u64 - 1) * 64 * 1024 * 1024
            || !hash(&self.other_sha256)
            || !hash(&self.snapshot_input_id)
        {
            return Err(INVALID);
        }
        let mut fields = serde_json::to_value(self).map_err(|_| INVALID)?;
        fields
            .as_object_mut()
            .ok_or(INVALID)?
            .remove("source_set_id");
        id(&fields)
    }

    /// Recompute a development archive binding from previously checked IDs.
    /// This checks the projection, without opening files or conferring access.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn checked_build_id(&self, snapshot: &str, module: &str) -> Option<String> {
        if !hash(module) {
            return None;
        }
        self.build_id(snapshot, module).ok()
    }

    fn build_id(&self, snapshot: &str, module: &str) -> Result<String> {
        if self.digest()? != self.source_set_id || snapshot != self.snapshot_input_id {
            return Err(MISMATCH);
        }
        id(&json!({"schema":1,"kind":"rentgen.build-inputs",
            "source_set_id":self.source_set_id,"module_input_id":module}))
    }
}

fn transition<T: Serialize>(receipt: &T) -> Result<Value> {
    let mut body = serde_json::to_value(receipt).map_err(|_| INVALID)?;
    let expected = body
        .as_object_mut()
        .and_then(|m| m.remove("transition_id"))
        .ok_or(INVALID)?;
    if id(&body)? != expected {
        return Err(MISMATCH);
    }
    Ok(body)
}

impl Artifact {
    fn validate(&self) -> Result<()> {
        if !matches!(
            (self.schema, &self.module_input_id, &self.build_inputs_id),
            (1, None, None) | (2, Some(_), None) | (3, Some(_), Some(_))
        ) || self.module_input_id.as_deref().is_some_and(|v| !hash(v))
            || self.build_inputs_id.as_deref().is_some_and(|v| !hash(v))
            || self.transition != "build"
            || !uuid(&self.operation_id)
            || !uuid(&self.project_id)
            || !uuid(&self.object_uuid)
            || !hash(&self.snapshot_id)
            || !location(&self.layer, &self.relative_path)
            || !hash(&self.source_sha256)
            || !hash(&self.artifact_sha256)
            || !matches!(self.backend.as_str(), "designer" | "edt")
            || !matches!(self.check.status.as_str(), "passed" | "failed" | "not_run")
        {
            return Err(INVALID);
        }
        let mut document = transition(self)?;
        let fields = document.as_object_mut().ok_or(INVALID)?;
        fields.remove("artifact_id");
        fields.remove("transition");
        if self.check.sha256 != self.source_sha256 || id(&document)? != self.artifact_id {
            return Err(MISMATCH);
        }
        Ok(())
    }
}

impl Applied {
    fn validate(&self) -> Result<()> {
        if self.schema != 1
            || self.transition != "apply"
            || !uuid(&self.operation_id)
            || !bounded(&self.database_id)
            || !hash(&self.artifact_sha256)
            || !hash(&self.artifact_id)
            || !hash(&self.source_sha256)
            || !hash(&self.running_revision)
            || !hash(&self.readback.artifact_id)
        {
            return Err(INVALID);
        }
        transition(self)?;
        Ok(())
    }
}

impl Snapshot {
    pub(crate) fn valid(&self) -> bool {
        uuid(&self.project_id) && hash(&self.snapshot_id) && self.snapshot_id == self.manifest_hash
    }
    pub(crate) fn matches(&self, project: &str, snapshot: &str) -> bool {
        self.valid() && self.project_id == project && self.snapshot_id == snapshot
    }
}

impl Source {
    pub(crate) fn matches(&self, binding: &crate::module_identity::Binding) -> bool {
        self.belongs_to(&self.snapshot)
            && binding.valid()
            && self
                .snapshot
                .matches(&binding.project_id, &binding.snapshot)
            && binding.path == format!("{}/{}", self.layer_id, self.relative_path)
            && binding.sha256 == self.raw_sha256
    }

    pub(crate) fn belongs_to(&self, snapshot: &Snapshot) -> bool {
        self.snapshot == *snapshot
            && snapshot.valid()
            && location(&self.layer_id, &self.relative_path)
            && hash(&self.raw_sha256)
    }
}

impl Draft {
    pub(crate) fn digest(&self) -> Result<&str> {
        if !uuid(&self.operation_id)
            || !uuid(&self.draft_id)
            || !(1..=9_007_199_254_740_991).contains(&self.revision)
            || !hash(&self.sha256)
        {
            return Err(INVALID);
        }
        Ok(&self.sha256)
    }
}

impl Selection {
    /// Identity of a checked editor session only. The active buffer may be
    /// dirty and must never be advertised as a source in the snapshot.
    pub(crate) fn working_binding(&self) -> Result<impl Serialize + '_> {
        self.saved()?;
        let working = self.working.as_ref().ok_or(MISMATCH)?;
        if working.save_unresolved
            || self.draft.is_some() != self.proposal_content_id.is_some()
            || !self.source_ref.relative_path.ends_with(".bsl")
            || self.source_set.is_some()
            || self.identity.is_some()
            || self.snapshot_input_id.is_some()
            || self.expected_database_id.is_some()
        {
            return Err(MISMATCH);
        }
        Ok((
            &self.source_ref,
            &self.draft,
            &self.proposal_content_id,
            &working.disk_sha256,
            working.dirty,
        ))
    }

    fn saved(&self) -> Result<&str> {
        let s = &self.source_ref;
        if !s.belongs_to(&s.snapshot)
            || self
                .proposal_content_id
                .as_deref()
                .is_some_and(|id| self.draft.is_none() || !hash(id))
            || self
                .expected_database_id
                .as_ref()
                .is_some_and(|s| !bounded(s))
            || self.working.as_ref().is_some_and(|w| !hash(&w.disk_sha256))
        {
            return Err(INVALID);
        }
        if let Some(d) = &self.draft {
            d.digest()
        } else {
            Ok(&s.raw_sha256)
        }
    }

    // A saved module is independent of the current database, editor buffer
    // and operation being attempted. Include the original bytes and the
    // separate form/owner descriptors, even for a replacement in a draft.
    fn module_input_id(&self) -> Result<Option<String>> {
        let Some(identity) = &self.identity else {
            if self.snapshot_input_id.is_some() {
                return Err(INVALID);
            }
            return Ok(None);
        };
        if !self.source_ref.matches(identity) {
            return Err(MISMATCH);
        }
        let snapshot = snapshot_input_id(identity)?;
        if self
            .snapshot_input_id
            .as_ref()
            .is_some_and(|v| *v != snapshot)
        {
            return Err(MISMATCH);
        }
        match (&self.draft, &self.proposal_content_id) {
            (None, _) => Ok(Some(snapshot)),
            (Some(draft), Some(proposal)) => draft_input_id(&snapshot, draft, proposal).map(Some),
            (Some(_), None) => Ok(None),
        }
    }
}

fn assessment(input: &Selection, evidence: Option<&Observations>) -> Result<Value> {
    let s = &input.source_ref;
    let saved = input.saved()?;
    let module_input_id = input.module_input_id()?;
    let build_inputs_id = input
        .source_set
        .as_ref()
        .map(|set| {
            set.build_id(
                input.snapshot_input_id.as_deref().ok_or(INVALID)?,
                module_input_id.as_deref().ok_or(INVALID)?,
            )
        })
        .transpose()?;
    let mut reasons = vec![];
    let editor = match &input.working {
        None => "read_only",
        Some(w) => {
            if w.save_unresolved {
                reasons.push("save_outcome_unknown");
            }
            if w.dirty {
                reasons.push("editor_buffer_unsaved");
                "dirty"
            } else if w.disk_sha256 != saved {
                reasons.push("working_copy_differs");
                "modified"
            } else {
                "clean"
            }
        }
    };
    let mut report = json!({"schema":1,"origin":if input.draft.is_some() {"draft"} else {"snapshot"},
        "saved_sha256": saved,"editor":editor,"build":"unobserved","database":"unobserved",
        "receipts_match":false,"live_verified":false});
    if let Some(d) = &input.draft {
        report["revision"] = json!(d.revision);
        report["save_operation_id"] = json!(d.operation_id);
    }
    // Unsaved work does not rewrite the receipt for a saved revision.
    let editor_reasons = reasons.len();
    if let Some(binding) = &input.identity {
        report["identity"] = json!(binding);
    }
    if let Some(id) = &module_input_id {
        report["module_input_id"] = json!(id);
    }
    if let (Some(set), Some(id)) = (&input.source_set, &build_inputs_id) {
        report["source_set"] = json!(set);
        report["build_inputs_id"] = json!(id);
    }
    if let Some(obs) = evidence {
        let source = &obs.source;
        if !matches!(obs.schema, 1..=3)
            || obs
                .artifact
                .as_ref()
                .is_some_and(|a| a.schema != obs.schema)
            || (obs.schema >= 2 && obs.artifact.is_none())
            || !matches!(obs.source_format.as_str(), "designer_xml" | "edt")
            || !uuid(&source.project_id)
            || !uuid(&source.object_uuid)
            || !hash(&source.snapshot_id)
            || !location(&source.layer, &source.relative_path)
            || !hash(&source.saved_sha256)
            || source.buffer_sha256.is_some()
            || (obs.artifact.is_none() && obs.applied.is_some())
        {
            return Err(INVALID);
        }
        let same = source.project_id == s.snapshot.project_id
            && source.snapshot_id == s.snapshot.snapshot_id
            && source.layer == s.layer_id
            && source.relative_path == s.relative_path;
        if same {
            report["object_uuid"] = json!(source.object_uuid);
            report["source_format"] = json!(obs.source_format);
            if input.identity.as_ref().is_some_and(|b| {
                b.source_format != obs.source_format || b.object.uuid != source.object_uuid
            }) {
                reasons.push("descriptor_identity_differs");
            }
        } else {
            reasons.push("source_identity_differs");
        }
        if source.saved_sha256 != saved {
            reasons.push("source_revision_differs");
        }
        if let Some(a) = &obs.artifact {
            a.validate()?;
            if input
                .draft
                .as_ref()
                .is_some_and(|d| d.operation_id == a.operation_id)
            {
                return Err(MISMATCH);
            }
            if a.project_id != source.project_id
                || a.snapshot_id != source.snapshot_id
                || a.layer != source.layer
                || a.relative_path != source.relative_path
                || a.object_uuid != source.object_uuid
            {
                reasons.push("build_identity_differs");
            }
            if a.source_sha256 != source.saved_sha256 {
                reasons.push("build_revision_differs");
            }
            report["receipt_binding"] = json!(match (&a.module_input_id, &module_input_id) {
                (None, _) => {
                    if input.draft.is_some() && reasons.len() == editor_reasons {
                        reasons.push("draft_binding_missing");
                    }
                    "legacy"
                }
                (Some(_), None) => {
                    reasons.push("module_input_unverified");
                    "unverified"
                }
                (Some(expected), Some(actual)) if expected != actual => {
                    reasons.push("module_input_differs");
                    "different"
                }
                (Some(_), Some(_)) => "matched",
            });
            if a.build_inputs_id.is_some() || build_inputs_id.is_some() {
                report["build_inputs_binding"] =
                    json!(match (&a.build_inputs_id, &build_inputs_id) {
                        (None, _) => "not_recorded",
                        (Some(_), None) => {
                            reasons.push("build_inputs_unverified");
                            "unverified"
                        }
                        (Some(expected), Some(actual)) if expected != actual => {
                            reasons.push("build_inputs_differ");
                            "different"
                        }
                        (Some(_), Some(_)) => "matched",
                    });
            }
            let aligned = reasons.len() == editor_reasons;
            if a.check.status != "passed" {
                reasons.push("build_check_not_passed");
            }
            report["build"] = json!(if aligned {
                a.check.status.as_str()
            } else {
                "stale"
            });
            if aligned {
                report["artifact_id"] = json!(a.artifact_id);
                report["backend"] = json!(a.backend);
            }
            if let Some(db) = &obs.applied {
                db.validate()?;
                if db.operation_id == a.operation_id
                    || input
                        .draft
                        .as_ref()
                        .is_some_and(|d| d.operation_id == db.operation_id)
                {
                    return Err(MISMATCH);
                }
                match &input.expected_database_id {
                    None => reasons.push("database_not_selected"),
                    Some(name) if *name != db.database_id => {
                        reasons.push("database_identity_differs")
                    }
                    Some(_) => {}
                }
                if db.artifact_id != a.artifact_id || db.artifact_sha256 != a.artifact_sha256 {
                    reasons.push("applied_artifact_differs");
                }
                if db.source_sha256 != a.source_sha256 {
                    reasons.push("applied_revision_differs");
                }
                if db.running_revision != db.source_sha256 {
                    reasons.push("running_revision_unconfirmed");
                }
                if !db.readback.confirmed || db.readback.artifact_id != db.artifact_id {
                    reasons.push("readback_unconfirmed");
                }
                report["database"] = json!(if reasons.len() == editor_reasons {
                    "receipt_matched"
                } else {
                    "stale"
                });
                report["receipts_match"] = json!(reasons.is_empty());
            }
        }
    }
    report["reasons"] = json!(reasons);
    Ok(report)
}

/// The selection comes from a fresh Core read. A separate frame preserves
/// original observation bytes, including duplicate keys rejected by serde.
pub fn compare(selection: &[u8], observations: &[u8]) -> Result<Value> {
    if selection.len() > 32768 || observations.len() > 65536 {
        return Err(INVALID);
    }
    let input: Selection = serde_json::from_slice(selection).map_err(|_| INVALID)?;
    let evidence: Option<Observations> = if observations.is_empty() {
        None
    } else {
        Some(serde_json::from_slice(observations).map_err(|_| INVALID)?)
    };
    assessment(&input, evidence.as_ref())
}
