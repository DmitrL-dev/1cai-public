//! Resolve an owned Delivery fixture from verified snapshot bytes.
//! No executable is opened, loaded or launched.
pub(super) mod archive;

use super::{invalid, Batch, Hooks};
use pyo3::prelude::*;
use rentgen_platform_research::{resolve, Error, MAX_BYTES, MAX_MANIFEST};
use rentgen_workbench_runtime::{
    attachment_hint, path_key,
    semantic::{hash, identity::common_template_uuid, Capture, Entry, Failure, Result},
};
use serde_json::{json, Value};

type CallSite = (String, String, u32, u32);
type CatalogLayer = (String, usize, String, String);
type TemplatePin = ((String, String), Vec<CatalogLayer>);
pub(super) const TEMPLATES: [&str; 2] = [
    "CommonTemplates/Delivery.xml",
    "CommonTemplates/Delivery/Delivery.mdo",
];

fn failure(e: Error) -> Failure {
    match e {
        Error::Limit => Failure::Limit,
        Error::Digest | Error::Binding => Failure::RefMismatch,
        _ => Failure::InvalidSource,
    }
}

fn exact<'a>(entries: &'a [Entry], path: &str, expected: &str, limit: usize) -> Result<&'a Entry> {
    exact_excluding(entries, path, expected, limit, None)
}

fn exact_excluding<'a>(
    entries: &'a [Entry],
    path: &str,
    expected: &str,
    limit: usize,
    alternative: Option<&str>,
) -> Result<&'a Entry> {
    let key = path_key(path).map_err(|_| Failure::InvalidQuery)?;
    let other = alternative.map(path_key).transpose()?;
    let mut found = None;
    for entry in entries {
        let current = path_key(&entry.path)?;
        if other.as_ref() == Some(&current) {
            return Err(Failure::RefMismatch);
        }
        if current == key {
            if found.is_some() || entry.path != path || entry.sha != hash(expected)? {
                return Err(Failure::RefMismatch);
            }
            if entry.size > limit {
                return Err(Failure::Limit);
            }
            found = Some(entry);
        }
    }
    found.ok_or(Failure::SourceNotFound)
}

fn connection(
    batch: &mut Batch,
    inventory: &[Entry],
    layer: &str,
    site: CallSite,
) -> Result<Value> {
    let (path, sha, line, column) = site;
    if path.split_once('/').map(|v| v.0) != Some(layer) || !path.ends_with(".bsl") {
        return Err(Failure::RefMismatch);
    }
    let module = exact(inventory, &path, &sha, 1 << 20)?;
    batch.authorize()?;
    let cancelled = Python::attach(|py| batch.cancelled.clone_ref(py));
    let deadline = batch.deadline;
    batch.with_bytes(module, |raw| {
        let source = std::str::from_utf8(raw).map_err(|_| Failure::InvalidSource)?;
        let active = || std::time::Instant::now() < deadline && Python::attach(|py| {
            matches!(cancelled.call0(py).and_then(|v| v.extract::<bool>(py)), Ok(false))
        });
        let hint = attachment_hint(source,module.sha,line,column,active)?
            .filter(|site| site.template == "Delivery")
            .ok_or(Failure::RefMismatch)?;
        let types = hint.call.candidates.iter().map(|c|
            json!({"name":c.name,"line":c.line,"column":c.column})
        ).collect::<Vec<_>>();
        Ok(json!({"source":path,"raw_sha256":sha,"line":line,"column":column,
            "attachment":{"template":hint.template,"alias":hint.alias,"line":hint.line,"column":hint.column},
            "method":hint.call.method,"receiver":hint.call.receiver,
            "candidates":types,"confirmed":null}))
    })
}

fn template(
    batch: &mut Batch,
    inventory: &[Entry],
    layer: &str,
    ((sha, uuid), layers): TemplatePin,
) -> Result<Value> {
    // A stable catalog can still disagree with the digest-verified source
    // document. Check their ordered layer lists before selecting a format.
    batch.authorize()?;
    let retained: Vec<(String, String, String, String)> = batch.core(|b, py| {
        b.session
            .bind(py)
            .call_method0("retained_layers")?
            .extract()
    })?;
    if retained.len() != layers.len() {
        return Err(Failure::RefMismatch);
    }
    for (i, ((id, kind, format, _), row)) in retained.iter().zip(&layers).enumerate() {
        if id != &row.0 || i != row.1 || kind != &row.2 || format != &row.3 {
            return Err(Failure::RefMismatch);
        }
    }
    let mut formats = layers.iter().filter(|row| row.0 == layer);
    let (_, _, _, format) = formats.next().ok_or(Failure::RefMismatch)?;
    if formats.next().is_some() {
        return Err(Failure::RefMismatch);
    }
    let index = match format.as_str() {
        "designer_xml" => 0,
        "edt" => 1,
        _ => return Err(Failure::RefMismatch),
    };
    let path = format!("{layer}/{}", TEMPLATES[index]);
    let other = format!("{layer}/{}", TEMPLATES[1 - index]);
    let descriptor = exact_excluding(inventory, &path, &sha, 64 * 1024, Some(&other))?;
    let id = common_template_uuid(batch, descriptor, format, "Delivery")?;
    if id != uuid {
        return Err(Failure::RefMismatch);
    }
    // A declaration alone cannot establish payload identity.
    Ok(
        json!({"source":path, "raw_sha256":sha, "uuid":id, "name":"Delivery",
        "source_format":format, "payload_verified":false}),
    )
}

fn inspect(
    batch: &mut Batch,
    request: (String, String, String),
    callsite: Option<CallSite>,
    declaration: Option<TemplatePin>,
) -> Result<String> {
    batch.authorize()?;
    if declaration.is_some() && callsite.is_none() {
        return Err(Failure::InvalidQuery);
    }
    let (path, manifest_sha, binary_sha) = request;
    hash(&batch.snapshot)?;
    hash(&manifest_sha)?;
    hash(&binary_sha)?;
    let base = path
        .strip_suffix("/MANIFEST.XML")
        .ok_or(Failure::InvalidQuery)?;
    let inventory = batch.inventory()?;
    let manifest = exact(&inventory, &path, &manifest_sha, MAX_MANIFEST)?;
    let (layer, folder) = base.split_once('/').unwrap_or((base, ""));
    if callsite.is_some() && folder != "Templates/Delivery" {
        return Err(Failure::RefMismatch);
    }
    let hint = callsite
        .map(|site| connection(batch, &inventory, layer, site))
        .transpose()?;
    let owner = declaration
        .map(|pin| template(batch, &inventory, layer, pin))
        .transpose()?;
    batch.authorize()?;
    let component =
        batch.with_bytes(manifest, |raw| resolve(raw, &manifest_sha).map_err(failure))?;
    let target = format!("{base}/{}", component.file());
    let binary = exact(&inventory, &target, &binary_sha, MAX_BYTES)?;
    batch.authorize()?;
    let selected = batch.with_bytes(binary, |raw| {
        component.verify(raw, &binary_sha).map_err(failure)
    })?;
    batch.finish()?;
    batch.authorize()?;
    let mut reply = json!({
        "schema":1, "profile":"owned-delivery-linux-x86_64",
        "project_id":batch.project, "snapshot_id":batch.snapshot,
        "manifest":path, "component":target, "selected":selected,
        "runtime_observed":false, "analyzer_started":false
    });
    if let Some(hint) = hint {
        reply["callsite"] = hint;
    }
    if let Some(owner) = owner {
        reply["template_declaration"] = owner;
    }
    Ok(reply.to_string())
}

#[pyfunction]
#[pyo3(signature = (pin, request, session, hooks, *, callsite=None, declaration=None))]
pub(super) fn owned_component(
    py: Python<'_>,
    pin: (String, String),
    request: (String, String, String),
    session: Py<PyAny>,
    hooks: Hooks,
    callsite: Option<CallSite>,
    declaration: Option<TemplatePin>,
) -> PyResult<String> {
    let mut batch = Batch::new(pin, session, hooks);
    py.detach(|| inspect(&mut batch, request, callsite, declaration))
        .map_err(|e| batch.error.unwrap_or_else(|| invalid(py, e)))
}

#[pyfunction]
#[pyo3(signature = (pin, request, session, hooks, *, archive_sha, callsite, declaration))]
pub(super) fn owned_archive(
    py: Python<'_>,
    pin: (String, String),
    request: (String, String, String),
    session: Py<PyAny>,
    hooks: Hooks,
    archive_sha: String,
    callsite: CallSite,
    declaration: TemplatePin,
) -> PyResult<String> {
    owned_selection(
        py,
        pin,
        request,
        session,
        hooks,
        archive_sha,
        callsite,
        declaration,
    )
    .map(|v| v.document())
}

#[pyfunction]
#[pyo3(signature = (pin, request, session, hooks, *, archive_sha, callsite, declaration))]
pub(super) fn owned_selection(
    py: Python<'_>,
    pin: (String, String),
    request: (String, String, String),
    session: Py<PyAny>,
    hooks: Hooks,
    archive_sha: String,
    callsite: CallSite,
    declaration: TemplatePin,
) -> PyResult<archive::Binding> {
    let mut batch = Batch::new(pin, session, hooks);
    py.detach(|| archive::inspect(&mut batch, request, archive_sha, callsite, declaration))
        .map_err(|e| batch.error.unwrap_or_else(|| invalid(py, e)))
}

#[pyfunction]
#[allow(clippy::too_many_arguments)] // Preserve the original PyO3 call and add one keyword-only option.
#[pyo3(signature = (old, new, profile, changed, identical, *, explain=false, binding=None))]
pub(super) fn owned_review(
    py: Python<'_>,
    old: PyRef<'_, archive::Binding>,
    new: PyRef<'_, archive::Binding>,
    profile: &str,
    changed: &[u8],
    identical: &[u8],
    explain: bool,
    binding: Option<archive::ReviewBinding>,
) -> PyResult<String> {
    old.review(&new, profile, changed, identical, explain, binding)
        .map_err(|error| invalid(py, error))
}
