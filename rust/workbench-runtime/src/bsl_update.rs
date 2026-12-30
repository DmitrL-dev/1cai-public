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

fn decide_all(docs: &[Layout<'_>; 3]) -> Result<(Vec<Action>, usize)> {
    let [base, current, upstream] = docs;
    if !base.same_envelope(current) || !base.same_envelope(upstream) {
        return Err(LAYOUT);
    }
    let actions: Vec<_> = (0..base.bodies.len())
        .map(|i| decide(base.body(i), current.body(i), upstream.body(i)))
        .collect();
    let changed = actions.iter().filter(|a| **a != Action::Unchanged).count();
    if changed > MAX_EDITS {
        return Err(LIMIT);
    }
    Ok((actions, changed))
}

fn plan(inputs: &Inputs, docs: &[Layout<'_>; 3], resolution: Option<&Resolution>) -> Result<Value> {
    let [base, current, upstream] = docs;
    let (mut actions, changed) = decide_all(docs)?;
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

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default, Serialize)]
struct TransferLimits {
    source_bytes: usize,
    lines: usize,
}

/// Native corpus experiment on newly admitted layouts only. No identities,
/// plans or module text leave the experiment. All edits are in memory.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
#[derive(Default, Serialize)]
pub struct MemberTransfer {
    modules: usize,
    single_body: usize,
    limited: usize,
    limited_by_reason: TransferLimits,
    applications: usize,
    bytes_verified: usize,
    order_verified: usize,
    strict_refused: usize,
    same_body_conflicts: usize,
    same_body_refused: usize,
}

#[cfg(not(target_arch = "wasm32"))]
impl MemberTransfer {
    pub fn observe(&mut self, bytes: &[u8]) -> MemberComparison {
        let (comparison, gained) = blocks::compare_members(bytes);
        if let Some(trial) = gained {
            self.modules += 1;
            if trial.layout.bodies.len() == 1 {
                self.single_body += 1;
            } else if let Err(reason) = self.exercise(trial, &comparison) {
                match reason {
                    "source_bytes" => self.limited_by_reason.source_bytes += 1,
                    "lines" => self.limited_by_reason.lines += 1,
                    _ => panic!("unexpected member transfer limit"),
                }
                self.limited = self.limited_by_reason.source_bytes + self.limited_by_reason.lines;
            }
        }
        comparison
    }

    fn reopen<'a>(
        bytes: &'a [u8],
        original: &MemberComparison,
        member: usize,
    ) -> Result<Layout<'a>> {
        let (comparison, gained) = blocks::compare_members(bytes);
        if let Err((LIMIT, reason)) = comparison.candidate {
            return Err(reason);
        }
        let trial = gained.expect("member transfer lost a trial layout");
        assert!(
            comparison.strict == original.strict
                && comparison.candidate == original.candidate
                && comparison.skipped == original.skipped
                && trial.member_body == member,
            "member transfer changed the lexical verdict"
        );
        Ok(trial.layout)
    }

    fn exercise(
        &mut self,
        trial: blocks::MemberLayout<'_>,
        original: &MemberComparison,
    ) -> Result<()> {
        let base = trial.layout;
        let member = trial.member_body;
        let n = base.bodies.len();
        let other = if member < n / 2 { n - 1 } else { 0 };
        let [start, end] = base.bodies[member].bytes;
        let peer = base.bodies[other].bytes[0];
        let (a, b) = if base.text.contains('\r') {
            ("// A\r\n", "// ББ\r\n")
        } else {
            ("// A\n", "// ББ\n")
        };
        let edit = |at, marker| {
            let mut text = base.text.to_owned();
            text.insert_str(at, marker);
            text
        };
        let current = edit(start, a);
        let upstream = edit(peer, b);
        let collision = edit(end, b);
        // Independent byte oracle. Insert from right to left in the original,
        // without using gaps, decisions or the production assembler.
        let mut expected = base.text.as_bytes().to_vec();
        let mut inserts = [(start, a), (peer, b)];
        inserts.sort_by_key(|&(at, _)| at);
        for (at, marker) in inserts.into_iter().rev() {
            expected.splice(at..at, marker.bytes());
        }
        let mut docs = [
            base,
            Self::reopen(current.as_bytes(), original, member)?,
            Self::reopen(upstream.as_bytes(), original, member)?,
        ];
        let collision = Self::reopen(collision.as_bytes(), original, member)?;
        for (keep, take) in [(member, other), (other, member)] {
            let (actions, changed) = decide_all(&docs).expect("member transfer decision failed");
            assert!(
                changed == 2
                    && actions[keep] == Action::KeepCurrent
                    && actions[take] == Action::TakeUpstream
            );
            let candidate = match assemble(&docs, &actions) {
                Ok(candidate) => candidate,
                Err(LIMIT) if expected.len() > MAX_SOURCE => return Err("source_bytes"),
                _ => panic!("member transfer assembly failed"),
            };
            assert!(
                candidate.as_bytes() == expected.as_slice(),
                "member transfer byte mismatch"
            );
            let result = Self::reopen(candidate.as_bytes(), original, member)?;
            self.applications += 1;
            self.bytes_verified += 1;
            self.strict_refused += 1;
            assert!(docs[0].same_envelope(&result));
            let (mut bytes, mut lines) = (0, 0);
            for (i, before) in docs[0].bodies.iter().enumerate() {
                let after = &result.bodies[i];
                assert!(after.bytes[0] == before.bytes[0] + bytes);
                assert!(after.lines[0] == before.lines[0] + lines);
                if i == member || i == other {
                    bytes += if i == member { a.len() } else { b.len() };
                    lines += 1;
                }
                assert!(after.bytes[1] == before.bytes[1] + bytes);
                assert!(after.lines[1] == before.lines[1] + lines);
            }
            self.order_verified += 1;
            docs.swap(1, 2);
        }
        // Even disjoint edits at opposite ends of one body must conflict.
        docs[2] = collision;
        let (actions, changed) = decide_all(&docs).expect("member conflict decision failed");
        assert!(changed == 1 && actions[member] == Action::Conflict);
        self.same_body_conflicts += 1;
        assert!(matches!(assemble(&docs, &actions), Err(INVALID)));
        self.same_body_refused += 1;
        Ok(())
    }
}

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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod member_edits {
    use super::*;

    const A_FIELD: &str = "X.Procedure = 1;\n";
    const A_VALUE: &str = "X.Value = 1;\nY = 3;\n";
    const B_FIELD: &str = "X.Процедура = 2;\n";
    const B_VALUE: &str = "X.Value = 2;\n";

    fn pair(a: &str, b: &str) -> String {
        format!("Procedure A()\n{a}EndProcedure\nProcedure B()\n{b}EndProcedure")
    }

    // Unlike the comment experiment, each version can independently pass strict parsing.
    fn read<'a>(text: &'a str, members: &[usize]) -> Layout<'a> {
        let (comparison, gained) = blocks::compare_members(text.as_bytes());
        assert_eq!(comparison.candidate, Ok(2));
        assert_eq!(comparison.skipped, members.len());
        assert_eq!(
            gained.as_ref().map(|g| g.member_body),
            members.first().copied()
        );
        if members.is_empty() {
            assert_eq!(comparison.strict, Ok(2));
            layout(text).unwrap()
        } else {
            assert!(matches!(
                comparison.strict,
                Err((LAYOUT, "declaration_nested", _))
            ));
            assert!(matches!(layout(text), Err(LAYOUT)));
            gained.unwrap().layout
        }
    }

    #[test]
    fn a_member_can_move_between_bodies_in_either_edit_order() {
        let first = pair(A_FIELD, B_VALUE);
        let second = pair(A_VALUE, B_FIELD);
        let neither = pair(A_VALUE, B_VALUE);
        let both = pair(A_FIELD, B_FIELD);
        // Independent UTF-8 byte and line spans. A changes height, B changes alphabet.
        for (from, base, expected, bytes, lines) in [
            (0, &first, &second, [[14, 34], [61, 87]], [[2, 4], [6, 7]]),
            (1, &second, &first, [[14, 31], [58, 71]], [[2, 3], [5, 6]]),
        ] {
            let mut docs = [
                read(base, &[from]),
                read(&neither, &[]),
                read(&both, &[0, 1]),
            ];
            for keep in [from, 1 - from] {
                let (actions, changed) = decide_all(&docs).unwrap();
                assert_eq!(changed, 2);
                assert!(actions[keep] == Action::KeepCurrent);
                assert!(actions[1 - keep] == Action::TakeUpstream);
                let candidate = assemble(&docs, &actions).unwrap();
                assert_eq!(candidate.as_bytes(), expected.as_bytes());
                let result = read(&candidate, &[1 - from]);
                assert!(docs[0].same_envelope(&result));
                for (i, body) in result.bodies.iter().enumerate() {
                    assert_eq!(body.name, ["A", "B"][i]);
                    assert_eq!(body.bytes, bytes[i]);
                    assert_eq!(body.lines, lines[i]);
                }
                docs.swap(1, 2);
            }
        }
    }

    #[test]
    fn removing_the_last_member_conflicts_with_editing_its_body() {
        let base = pair(A_VALUE, B_FIELD);
        let current = pair(A_VALUE, B_VALUE);
        let upstream = pair(A_FIELD, "X.Процедура = 3;\n");
        let docs = [
            read(&base, &[1]),
            read(&current, &[]),
            read(&upstream, &[0, 1]),
        ];
        let (actions, changed) = decide_all(&docs).unwrap();
        assert_eq!(changed, 2);
        assert!(actions == [Action::TakeUpstream, Action::Conflict]);
        assert_eq!(assemble(&docs, &actions), Err(INVALID));
    }

    #[test]
    fn editing_opposite_ends_of_a_chain_still_conflicts_in_one_body() {
        let base = pair("Root.Item.Procedure.Field.Value = 1;\n", B_VALUE);
        let current = pair("Root().Item.Procedure.Field.Value = 1;\n", B_VALUE);
        let upstream = pair("Root.Item.Procedure.Field[0].Value = 1;\n", B_VALUE);
        let mut docs = [
            read(&base, &[0]),
            read(&current, &[0]),
            read(&upstream, &[0]),
        ];
        for _ in 0..2 {
            let (actions, changed) = decide_all(&docs).unwrap();
            assert_eq!(changed, 1);
            assert!(actions == [Action::Conflict, Action::Unchanged]);
            assert_eq!(assemble(&docs, &actions), Err(INVALID));
            docs.swap(1, 2);
        }
    }

    #[test]
    fn a_member_change_does_not_authorize_header_or_directive_changes() {
        let base = pair(A_FIELD, B_VALUE);
        let current = pair(A_VALUE, B_VALUE);
        let both = pair(A_FIELD, B_FIELD);
        for upstream in [
            both.replace("B()", "B(Arg)"),
            pair(A_FIELD, &format!("#If Client Then\n{B_FIELD}#EndIf\n")),
        ] {
            let docs = [
                read(&base, &[0]),
                read(&current, &[]),
                read(&upstream, &[0, 1]),
            ];
            assert!(matches!(decide_all(&docs), Err(LAYOUT)));
        }
    }

    #[test]
    fn an_ambiguous_argument_inside_a_named_call_prevents_transfer() {
        let input = pair("X = Root.Procedure.Get(A..Item.Function).Value;\n", B_VALUE);
        let (comparison, gained) = blocks::compare_members(input.as_bytes());
        assert_eq!(comparison.skipped, 1);
        assert_eq!(comparison.candidate, Err((LAYOUT, "declaration_depth")));
        assert!(gained.is_none());
    }

    #[test]
    fn the_first_member_cannot_hide_an_invalid_second_body() {
        for b in [
            "X.Procedure();\n",
            "Procedure Nested()\nEndProcedure\n",
            "X. // split\nItem.Procedure = 1;\n",
            "X.Procedure.Item..Value = 1;\n",
        ] {
            let input = pair(A_FIELD, b);
            let (comparison, gained) = blocks::compare_members(input.as_bytes());
            assert_eq!(comparison.skipped, 1);
            assert_eq!(comparison.candidate, Err((LAYOUT, "declaration_nested")));
            assert!(gained.is_none());
        }
    }
}
