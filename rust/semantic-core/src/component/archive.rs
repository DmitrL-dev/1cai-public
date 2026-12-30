//! Inspect a single owned Designer fixture without asking the operating
//! system to load a library or to materialize an archive member on disk.
use super::{connection, exact, failure, template, Batch, CallSite, TemplatePin};
use pyo3::prelude::*;
use rentgen_input_core::{read_pair, ErrorCode};
use rentgen_platform_research::{
    diff::{self, View, MAX_REPLY},
    select, Selected, MAX_BYTES, MAX_MANIFEST,
};
use rentgen_workbench_runtime::{
    digest,
    semantic::{hash, hex, scope, Capture, Failure, Result},
};
use serde_json::{json, Value};

const PAYLOAD: &str = "CommonTemplates/Delivery/Ext/Template.bin";
const ARCHIVE_LIMIT: usize = 2 * MAX_BYTES;

// Private Core inputs only. Registry, head and source revisions, the operator's
// engine/adapter/Core pins, and (only for a reopen) the original comparison ID.
pub(crate) type ReviewBinding = (String, (u64, u64), (String, String, String), Option<String>);

// Only a completed capture can produce this internal handle. It has no
// public constructor, no payload bytes and no authority to reopen a file.
#[pyclass(frozen, module = "_rentgen_semantic")]
pub(crate) struct Binding {
    project: String,
    snapshot: String,
    path: String,
    archive_sha: String,
    size: usize,
    selected: Selected,
    owner: Value,
    hint: Value,
}

impl Binding {
    pub(super) fn document(&self) -> String {
        json!({
            "schema":1, "profile":"owned-delivery-archive-linux-x86_64",
            "project_id":self.project, "snapshot_id":self.snapshot,
            "archive":{"source":self.path,"raw_sha256":self.archive_sha,"bytes":self.size,
                       "manifest_member":"MANIFEST.XML","component_member":"delivery.so"},
            "selected":self.selected, "template_declaration":self.owner, "callsite":self.hint,
            "runtime_observed":false, "analyzer_started":false
        })
        .to_string()
    }

    fn side(&self) -> Value {
        json!({"snapshot":self.snapshot,"archive_sha256":self.archive_sha,"selected":self.selected})
    }

    pub(super) fn review(
        &self,
        other: &Self,
        profile: &str,
        changed: &[u8],
        identical: &[u8],
        explain: bool,
        binding: Option<ReviewBinding>,
    ) -> Result<String> {
        if changed.len() > MAX_REPLY || identical.len() > MAX_REPLY {
            return Err(Failure::Limit);
        }
        if self.project != other.project
            || self.snapshot == other.snapshot
            || self.path != other.path
            || self.archive_sha == other.archive_sha
            || self.owner != other.owner
            || self.hint != other.hint
            || self.selected.manifest_sha256 != other.selected.manifest_sha256
            || self.selected.sha256 == other.selected.sha256
        {
            return Err(Failure::RefMismatch);
        }
        // The adapter validates the two complete pages as a pair, including
        // their order, binary IDs, diff ID and identical partial-result codes.
        let pages = diff::compare(profile, &self.selected, &other.selected, |view| {
            Ok(match view {
                View::Changed => changed,
                View::Identical => identical,
            }
            .to_vec())
        })
        .map_err(failure)?;
        let mut report = json!({
            "schema":1, "profile":"owned-delivery-review-linux-x86_64", "zword":profile,
            "project_id":self.project, "old":self.side(), "new":other.side(),
            "archive_source":self.path, "template_declaration":self.owner, "callsite":self.hint,
            "comparison":pages, "runtime_observed":false, "analyzer_started":false,
            "call_to_export_confirmed":false
        });
        if let Some((registry, revisions, (engine, adapter, module), expected)) = binding {
            for pin in [&engine, &adapter, &module] {
                hash(pin).map_err(|_| Failure::InvalidQuery)?;
            }
            // The base report already includes the ordered snapshots, exact
            // call, declaration, archive, selections, profile and both views.
            // Bind the original private bytes too, even when a changed field
            // is intentionally omitted from the presentation.
            let key = serde_json::to_vec(&(
                "rentgen-owned-review-v1",
                scope(&registry, &self.project),
                revisions,
                (engine, adapter, module),
                View::Changed.listing_arguments(),
                View::Identical.listing_arguments(),
                digest(changed),
                digest(identical),
                &report,
            ))
            .map_err(|_| Failure::InvalidSource)?;
            let id = hex(digest(&key));
            if expected.as_ref().is_some_and(|saved| saved != &id) {
                return Err(Failure::RefMismatch);
            }
            report["review_id"] = Value::String(id);
        }
        if explain {
            report["explanation"] = self.explain(&pages)?;
        }
        Ok(report.to_string())
    }

    // Never interpolate an analyzer message, project path or raw BSL string.
    // All names in these two lists belong to the reviewed export vocabulary.
    fn explain(&self, pages: &[diff::Comparison; 2]) -> Result<Value> {
        let line = self.hint["line"].as_u64().ok_or(Failure::RefMismatch)?;
        let attachment = self.hint["attachment"]["line"]
            .as_u64()
            .ok_or(Failure::RefMismatch)?;
        let candidates = self.hint["candidates"]
            .as_array()
            .ok_or(Failure::RefMismatch)?
            .len();
        let reasons = pages[0]
            .partial_codes
            .iter()
            .map(|code| diff::limitation(code).ok_or(Failure::InvalidSource))
            .collect::<Result<Vec<_>>>()?;
        let names = |page: &diff::Comparison| {
            if page.inferred.is_empty() {
                "нет в этой выборке".to_owned()
            } else {
                page.inferred.join(", ")
            }
        };
        Ok(json!({
            "schema":1, "partial":!reasons.is_empty(), "limitations":reasons,
            "location":format!("BSL, строка {line}. Подключение общего макета Delivery на строке {attachment}. Вариантов типа по исходнику — {candidates}."),
            "changed":format!("Изменения по данным Zword — {}.", names(&pages[0])),
            "identical":format!("Совпадения по данным Zword — {}.", names(&pages[1])),
            "unconfirmed":"Функции сопоставлены по имени. Какой тип создан и какой экспорт вызван, неизвестно. Для проверки нужен сеанс платформы с подтверждённой версией библиотеки."
        }))
    }
}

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
) -> Result<Binding> {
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
    Ok(Binding {
        project: batch.project.clone(),
        snapshot: batch.snapshot.clone(),
        path,
        archive_sha,
        size: payload.size,
        selected,
        owner,
        hint,
    })
}
