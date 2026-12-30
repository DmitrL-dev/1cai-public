//! Read-only, atomic BSL body decisions for a saved draft and a retained head.
//! The adapter is responsible for current authorization and obtaining these exact inputs.
//! No native validation, write capability, filesystem, execution or inference of ancestry.
use crate::{
    module_identity::Binding,
    revision::{draft_input_id, hash, snapshot_input_id, Draft, Head, Source},
    scan::blocks::{self, layout, Layout, LAYOUT, LIMIT},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const INVALID: &str = "BSL_UPDATE_INVALID";
const MISMATCH: &str = "BSL_UPDATE_MISMATCH";
const CHANGED: &str = "BSL_UPDATE_IDENTITY_CHANGED";
const DECISION: &str = "BSL_UPDATE_DECISION";
pub const MAX_META: usize = 32 * 1024;
pub const MAX_RESOLUTION: usize = 16 * 1024;
pub const MAX_SOURCE: usize = 1 << 20;
const MAX_EDITS: usize = 256;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    base: Binding,
    upstream: Binding,
    source_ref: Source,
    upstream_ref: Source,
    head: Head,
    draft: Draft,
    proposal_content_id: String,
    sizes: [usize; 3],
}

fn sha(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes.as_ref()))
}

impl Inputs {
    fn validate_binding(&self) -> Result<()> {
        if self.sizes.iter().any(|n| *n > MAX_SOURCE) {
            return Err(LIMIT);
        }
        let (base, upstream, head) = (&self.base, &self.upstream, &self.head);
        if !hash(&self.proposal_content_id)
            || !self.source_ref.matches(base)
            || !self.upstream_ref.matches(upstream)
            || !head.matches(&upstream.project_id, &upstream.snapshot)
            || head.project_id != base.project_id
            || base.snapshot == upstream.snapshot
        {
            return Err(MISMATCH);
        }
        if base.path != upstream.path
            || base.source_format != upstream.source_format
            || base.encoding != upstream.encoding
            || base.object != upstream.object
            || base.owner != upstream.owner
        {
            return Err(CHANGED);
        }
        Ok(())
    }

    fn documents<'a>(&self, payload: &'a [u8]) -> Result<[&'a str; 3]> {
        self.validate_binding()?;
        let [a, b, c] = self.sizes;
        if payload.len() != a + b + c {
            return Err(MISMATCH);
        }
        let (base, upstream) = (&self.base, &self.upstream);
        let checked = |data: &'a [u8], pin: &str| -> Result<&'a str> {
            if sha(data) != pin {
                return Err(MISMATCH);
            }
            simdutf8::basic::from_utf8(data).map_err(|_| "BSL_UPDATE_FORMAT")
        };
        Ok([
            checked(&payload[..a], &base.sha256)?,
            checked(
                &payload[a..a + b],
                self.draft.digest().map_err(|_| INVALID)?,
            )?,
            checked(&payload[a + b..], &upstream.sha256)?,
        ])
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Unchanged,
    SameChange,
    KeepCurrent,
    TakeUpstream,
    Conflict,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Side {
    Current,
    Upstream,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    index: usize,
    side: Side,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Resolution {
    schema: u8,
    conflict_plan_id: String,
    choices: Vec<Choice>,
}

impl Resolution {
    fn validate(&self, parent: &Value, conflicts: &[usize]) -> Result<()> {
        if self.schema != 1 || !hash(&self.conflict_plan_id) {
            return Err(DECISION);
        }
        if conflicts.is_empty() || self.conflict_plan_id != plan_id(parent)? {
            return Err("BSL_UPDATE_STALE_DECISION");
        }
        if self.choices.len() != conflicts.len()
            || !self
                .choices
                .iter()
                .enumerate()
                .all(|(i, choice)| choice.index == i)
        {
            return Err(DECISION);
        }
        Ok(())
    }
}

fn plan_id(body: &Value) -> Result<String> {
    Ok(sha(serde_json::to_vec(body).map_err(|_| INVALID)?))
}

pub(crate) struct GitPlan {
    pub files: usize,
    pub draft: Draft,
    pub proposal_content_id: String,
    pub source_ref_sha256: String,
}

// The plan has already been computed from freshly authorized bytes. Rebind
// its exact contents to this Git observation without retaining source text.
// Return the minimum number of distinct paths needed in each retained tree.
pub(crate) fn git_plan(
    raw: &[u8],
    id: &str,
    project: &str,
    base: &str,
    tip: &str,
    head: &Value,
) -> Result<GitPlan> {
    if raw.is_empty() || raw.len() > 1024 * 1024 {
        return Err(LIMIT);
    }
    let mut plan: Value = serde_json::from_slice(raw).map_err(|_| INVALID)?;
    let recorded = plan
        .as_object_mut()
        .ok_or(INVALID)?
        .remove("plan_id")
        .ok_or(INVALID)?;
    if recorded != id
        || plan_id(&plan)? != id
        || plan["schema"] != 1
        || !matches!(
            plan["scope"].as_str(),
            Some("bsl-body-preview-v1" | "bsl-body-resolution-v1")
        )
        || !matches!(plan["status"].as_str(), Some("preview" | "conflict"))
        || plan["write_allowed"] != false
        || plan["live_verified"] != false
        || plan["ancestry_verified"] != false
        || plan["inputs"]["head"] != *head
    {
        return Err(MISMATCH);
    }
    let inputs: Inputs = serde_json::from_value(plan["inputs"].take()).map_err(|_| INVALID)?;
    inputs.validate_binding()?;
    inputs.draft.digest().map_err(|_| INVALID)?;
    let b = &inputs.base;
    if b.project_id != project || b.snapshot != base || inputs.upstream.snapshot != tip {
        return Err(MISMATCH);
    }
    // Binding::valid derives the two descriptor locations from the module.
    // No selected path may be part of the Git metadata excluded by Core.
    let mut paths = vec![&b.path, &b.object.path];
    if let Some(owner) = &b.owner {
        if owner.path != b.object.path {
            paths.push(&owner.path);
        }
    }
    if paths.iter().any(|p| {
        p.split('/')
            .skip(1)
            .any(|segment| segment.eq_ignore_ascii_case(".git"))
    }) {
        return Err(MISMATCH);
    }
    Ok(GitPlan {
        files: paths.len(),
        draft: inputs.draft,
        proposal_content_id: inputs.proposal_content_id,
        source_ref_sha256: sha(json!(inputs.source_ref).to_string()),
    })
}

fn decide(base: &str, current: &str, upstream: &str) -> Action {
    if current == upstream {
        if current == base {
            Action::Unchanged
        } else {
            Action::SameChange
        }
    } else if base == current {
        Action::TakeUpstream
    } else if base == upstream {
        Action::KeepCurrent
    } else {
        Action::Conflict
    }
}

fn span(doc: &Layout<'_>, i: usize) -> Value {
    let body = &doc.bodies[i];
    json!({"bytes":body.bytes,"lines":body.lines,"sha256":sha(doc.body(i))})
}

fn append(candidate: &mut String, text: &str) -> Result<()> {
    if text.len() > MAX_SOURCE - candidate.len() {
        return Err(LIMIT);
    }
    candidate.push_str(text);
    Ok(())
}

fn assemble(docs: &[Layout<'_>; 3], actions: &[Action]) -> Result<String> {
    let [base, current, upstream] = docs;
    let mut candidate = String::with_capacity(current.text.len());
    for (i, action) in actions.iter().enumerate() {
        append(&mut candidate, base.gap(i))?;
        let selected = match action {
            Action::Conflict => return Err(INVALID),
            Action::TakeUpstream => upstream,
            _ => current,
        };
        append(&mut candidate, selected.body(i))?;
    }
    append(&mut candidate, base.gap(actions.len()))?;
    Ok(candidate)
}

fn plan(inputs: &Inputs, docs: &[Layout<'_>; 3], resolution: Option<&Resolution>) -> Result<Value> {
    let [base, current, upstream] = docs;
    if !base.same_envelope(current) || !base.same_envelope(upstream) {
        return Err(LAYOUT);
    }
    let mut actions: Vec<_> = (0..base.bodies.len())
        .map(|i| decide(base.body(i), current.body(i), upstream.body(i)))
        .collect();
    let changed = actions.iter().filter(|a| **a != Action::Unchanged).count();
    if changed > MAX_EDITS {
        return Err(LIMIT);
    }
    let evidence = |i: usize, action: Action| {
        json!({"action":action,"name":base.bodies[i].name,
        "base":span(base,i),"current":span(current,i),"upstream":span(upstream,i)})
    };
    let mut report = json!({"schema":1,"scope":"bsl-body-preview-v1","inputs":inputs,
        "blocks":actions.len(),"write_allowed":false,"live_verified":false,"ancestry_verified":false});
    let mut out = json!({});
    let conflicts: Vec<_> = (0..actions.len())
        .filter(|&i| actions[i] == Action::Conflict)
        .collect();
    if !conflicts.is_empty() {
        report["status"] = json!("conflict");
        report["conflicts"] = Value::Array(
            conflicts
                .iter()
                .map(|&i| evidence(i, Action::Conflict))
                .collect(),
        );
        if resolution.is_none() {
            // For the local picker only. Preserve the v1 plan byte for byte,
            // and never put a source excerpt in the conflict response.
            out["common_prefix_lines"] = json!(conflicts
                .iter()
                .map(|&i| current
                    .body(i)
                    .lines()
                    .zip(upstream.body(i).lines())
                    .take_while(|(a, b)| a == b)
                    .count())
                .collect::<Vec<_>>());
        }
    }
    if let Some(request) = resolution {
        // Rebuild the exact prior conflict report from authorized bytes.
        // No entry can address a non-conflicting body or leave one undecided.
        request.validate(&report, &conflicts)?;
        for (&body, choice) in conflicts.iter().zip(&request.choices) {
            actions[body] = match choice.side {
                Side::Current => Action::KeepCurrent,
                Side::Upstream => Action::TakeUpstream,
            };
        }
        report.as_object_mut().ok_or(INVALID)?.remove("conflicts");
        report["scope"] = json!("bsl-body-resolution-v1");
        report["resolution"] = json!(request);
    }
    if conflicts.is_empty() || resolution.is_some() {
        let candidate = assemble(docs, &actions)?;
        // Re-open the assembled bytes. Even the unchanged regions must still
        // align with the same named blocks before an expected diff is shown.
        let result = layout(&candidate)?;
        if !base.same_envelope(&result) {
            return Err(LAYOUT);
        }
        let mut changes = Vec::with_capacity(changed);
        let mut from_current = Vec::new();
        let mut from_upstream = Vec::new();
        for (i, action) in actions.iter().enumerate() {
            let local = result.body(i) != current.body(i);
            let incoming = result.body(i) != upstream.body(i);
            if local != (*action == Action::TakeUpstream)
                || incoming != (*action == Action::KeepCurrent)
            {
                return Err(MISMATCH);
            }
            if *action == Action::Unchanged {
                continue;
            }
            if local {
                from_current.push(changes.len())
            }
            if incoming {
                from_upstream.push(changes.len())
            }
            let mut row = evidence(i, *action);
            if let Ok(index) = conflicts.binary_search(&i) {
                row["conflict_index"] = json!(index);
            }
            row["candidate"] = span(&result, i);
            changes.push(row);
        }
        report["status"] = json!("preview");
        report["changes"] = Value::Array(changes);
        report["expected_diff"] = json!({"current":from_current, "upstream":from_upstream});
        report["candidate_sha256"] = json!(sha(&candidate));
        out["candidate"] = Value::String(candidate);
    }
    report["plan_id"] = json!(plan_id(&report)?);
    out["plan"] = report;
    Ok(out)
}

/// Counts lexical bodies accepted by the preview. This does not attest
/// provenance, identity, agreement between versions or BSL correctness.
pub fn inspect_layout(bytes: &[u8]) -> Result<usize> {
    blocks::inspect(bytes, MAX_SOURCE).map_err(|e| e.code)
}

/// For the native corpus benchmark only. Report the first failed check as
/// (public code, fixed reason), without retaining names, positions or text.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub fn inspect_layout_diagnostic(
    bytes: &[u8],
) -> std::result::Result<usize, (&'static str, &'static str)> {
    blocks::inspect(bytes, MAX_SOURCE).map_err(|e| (e.code, e.reason))
}

#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub use blocks::{inspect_member_candidate, DeclarationSite, MemberComparison};

/// Return the same first rejection with optional, fixed-label context from
/// the very same parse. No positions or fragments of input leave the parser.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub fn inspect_layout_site(
    bytes: &[u8],
) -> std::result::Result<usize, (&'static str, &'static str, Option<DeclarationSite>)> {
    blocks::inspect(bytes, MAX_SOURCE).map_err(|e| (e.code, e.reason, e.site.map(|site| *site)))
}

/// Payload concatenates the exact UTF-8 base, saved replacement and retained head.
/// On conflict only bounded evidence is returned. This is never an apply receipt.
pub fn preview(header: &[u8], payload: &[u8]) -> Result<Value> {
    evaluate(header, payload, None)
}

/// A dry run for one explicit set of decisions on an exact conflict plan.
/// The caller must reread the saved inputs after collecting the choices.
/// No partial candidate is returned, even if only one choice is missing.
pub fn resolve(header: &[u8], payload: &[u8], decisions: &[u8]) -> Result<Value> {
    if decisions.len() > MAX_RESOLUTION {
        return Err(LIMIT);
    }
    let resolution: Resolution = serde_json::from_slice(decisions).map_err(|_| DECISION)?;
    if resolution.choices.len() > MAX_EDITS {
        return Err(LIMIT);
    }
    evaluate(header, payload, Some(&resolution))
}

fn evaluate(header: &[u8], payload: &[u8], resolution: Option<&Resolution>) -> Result<Value> {
    if header.len() > MAX_META || payload.len() > 3 * MAX_SOURCE {
        return Err(LIMIT);
    }
    let inputs: Inputs = serde_json::from_slice(header).map_err(|_| INVALID)?;
    let [base, current, upstream] = inputs.documents(payload)?;
    let mut result = plan(
        &inputs,
        &[layout(base)?, layout(current)?, layout(upstream)?],
        resolution,
    )?;
    // These IDs are deterministic projections of the checked inputs already
    // covered by plan_id. Keep existing plans stable across the upgrade.
    let base_id = snapshot_input_id(&inputs.base).map_err(|_| INVALID)?;
    let next_id = snapshot_input_id(&inputs.upstream).map_err(|_| INVALID)?;
    let draft_id = draft_input_id(&base_id, &inputs.draft, &inputs.proposal_content_id)
        .map_err(|_| INVALID)?;
    result["module_inputs"] = json!({"base":base_id,"draft":draft_id,"upstream":next_id});
    Ok(result)
}
