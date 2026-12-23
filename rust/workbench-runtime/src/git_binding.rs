//! Correlate a fresh Core Git observation with the selection that requested it.
//! This does not run Git, authenticate an arbitrary report, or grant permission.
use crate::revision::{hash, uuid, Draft, Head, Snapshot};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub mod files;

const INVALID: &str = "GIT_BASE_MISMATCH";

// Optional extensions must be absent on v1. An explicit null must never
// turn a requested three-commit verification into a two-commit result.
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    project_id: String,
    base_snapshot: String,
    snapshot: String,
    head: Head,
    git_sha256: String,
    base_commit: String,
    tip_commit: String,
    #[serde(default, deserialize_with = "present")]
    draft_commit: Option<String>,
    plan_id: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Tree {
    snapshot: Snapshot,
    commit: String,
    object_format: String,
    tree: String,
    source_digest: String,
    files: usize,
    git_metadata_files: usize,
    tree_entries_outside_snapshot: usize,
    tree_entries_outside_layers: usize,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Current {
    commit: String,
    object_format: String,
    tree: String,
    files: usize,
    draft: Draft,
    proposal_content_id: String,
    source_ref_sha256: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    schema: u8,
    scope: String,
    project_id: String,
    git_sha256: String,
    merge_base: String,
    head: Head,
    base: Tree,
    upstream: Tree,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    current: Option<Current>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    tracked_files_verified: Option<bool>,
    git_ancestry_verified: bool,
    capture_origin_verified: bool,
    vendor_verified: bool,
    full_tree_verified: bool,
    live_verified: bool,
    write_allowed: bool,
    evidence_id: String,
}

fn canonical_oid(value: &str, width: usize) -> bool {
    value.len() == width
        && matches!(width, 40 | 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

impl Tree {
    fn covered(&self) -> bool {
        self.tree_entries_outside_snapshot == 0 && self.tree_entries_outside_layers == 0
    }

    fn matches(&self, request: &Request, pin: &str, commit: &str) -> bool {
        let width = request.base_commit.len();
        self.snapshot.matches(&request.project_id, pin)
            && self.commit == commit
            && canonical_oid(commit, width)
            && canonical_oid(&self.tree, width)
            && self.object_format == if width == 40 { "sha1" } else { "sha256" }
            && hash(&self.source_digest)
            && (1..=100_000).contains(&self.files)
            && self.git_metadata_files <= 100_000 - self.files
            && self.tree_entries_outside_snapshot <= 2_000_000
            && self.tree_entries_outside_layers <= 2_000_000
    }
}

impl Observation {
    fn matches_selection(&self, r: &Request) -> bool {
        match (&r.draft_commit, &self.current, self.tracked_files_verified) {
            (None, None, None) => self.schema == 1 && self.scope == "retained-git-base-v1",
            (Some(commit), Some(side), Some(true)) => {
                let width = r.base_commit.len();
                self.schema == 2
                    && self.scope == "retained-git-merge-base-v2"
                    && r.plan_id.is_some()
                    && commit != &r.tip_commit
                    && commit != &r.base_commit
                    && &side.commit == commit
                    && canonical_oid(commit, width)
                    && canonical_oid(&side.tree, width)
                    && side.object_format == self.base.object_format
                    && side.files == self.base.files
                    && self.base.covered()
                    && self.upstream.covered()
            }
            _ => false,
        }
    }
}

fn digest(v: &Value) -> String {
    format!("{:x}", Sha256::digest(v.to_string().as_bytes()))
}

pub fn correlate(request: &[u8], observation: &[u8]) -> Result<Value, &'static str> {
    correlate_plan(request, observation, &[])
}

pub fn correlate_plan(
    request: &[u8],
    observation: &[u8],
    plan: &[u8],
) -> Result<Value, &'static str> {
    if request.len() > 8192 || observation.len() > 16384 {
        return Err(INVALID);
    }
    let r: Request = serde_json::from_slice(request).map_err(|_| INVALID)?;
    let o: Observation = serde_json::from_slice(observation).map_err(|_| INVALID)?;
    if !o.matches_selection(&r)
        || !uuid(&r.project_id)
        || !hash(&r.git_sha256)
        || r.git_sha256 != o.git_sha256
        || !hash(&r.base_snapshot)
        || !hash(&r.snapshot)
        || r.base_snapshot == r.snapshot
        || r.base_commit == r.tip_commit
        || r.base_commit != o.merge_base
        || r.project_id != o.project_id
        || o.head != r.head
        || !o.head.matches(&r.project_id, &r.snapshot)
        || !o.base.matches(&r, &r.base_snapshot, &r.base_commit)
        || !o.upstream.matches(&r, &r.snapshot, &r.tip_commit)
        || !o.git_ancestry_verified
        || o.capture_origin_verified
        || o.vendor_verified
        || o.full_tree_verified
        || o.live_verified
        || o.write_allowed
        || r.plan_id.as_deref().is_some_and(|v| !hash(v))
    {
        return Err(INVALID);
    }
    let mut body = serde_json::to_value(&o).map_err(|_| INVALID)?;
    if let Some(id) = &r.plan_id {
        let needed = crate::bsl_update::git_plan(
            plan,
            id,
            &r.project_id,
            &r.base_snapshot,
            &r.snapshot,
            &body["head"],
        )
        .map_err(|_| INVALID)?;
        if o.base.files.min(o.upstream.files) < needed.files
            || o.current.as_ref().is_some_and(|side| {
                side.draft != needed.draft
                    || side.proposal_content_id != needed.proposal_content_id
                    || side.source_ref_sha256 != needed.source_ref_sha256
            })
        {
            return Err(INVALID);
        }
    } else if !plan.is_empty() {
        return Err(INVALID);
    }
    body.as_object_mut().ok_or(INVALID)?.remove("evidence_id");
    if digest(&body) != o.evidence_id {
        return Err(INVALID);
    }
    let scope = if o.current.is_some() {
        "git-merge-selection-v2"
    } else {
        "git-selection-v1"
    };
    let mut correlation = json!({"schema":o.schema,"scope":scope,"evidence_id":o.evidence_id,
        "plan_id":r.plan_id,"write_allowed":false,"live_verified":false});
    correlation["comparison_id"] = json!(digest(&correlation));
    Ok(correlation)
}
