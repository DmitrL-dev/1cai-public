//! Resolve one approved, unpacked Delivery fixture. No executable is opened,
//! loaded or launched. A manifest name can only select an existing Core ref.
use super::{invalid, Batch, Hooks};
use pyo3::prelude::*;
use rentgen_platform_research::{resolve, Error, MAX_BYTES, MAX_MANIFEST};
use rentgen_workbench_runtime::{
    attachment_hint, path_key,
    semantic::{hash, Capture, Entry, Failure, Result},
};
use serde_json::{json, Value};

type CallSite = (String, String, u32, u32);

fn failure(e: Error) -> Failure {
    match e {
        Error::Limit => Failure::Limit,
        Error::Digest | Error::Binding => Failure::RefMismatch,
        _ => Failure::InvalidSource,
    }
}

fn exact<'a>(entries: &'a [Entry], path: &str, expected: &str, limit: usize) -> Result<&'a Entry> {
    let key = path_key(path).map_err(|_| Failure::InvalidQuery)?;
    let mut found = None;
    for entry in entries {
        if path_key(&entry.path)? == key {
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

fn connection(batch: &mut Batch, inventory: &[Entry], base: &str, site: CallSite) -> Result<Value> {
    let (path, sha, line, column) = site;
    let (layer, folder) = base.split_once('/').ok_or(Failure::RefMismatch)?;
    // This convention belongs to the unpacked fixture only. Do not assume
    // that arbitrary Designer or EDT exports use it.
    if path.split_once('/').map(|v| v.0) != Some(layer)
        || !path.ends_with(".bsl")
        || folder != "Templates/Delivery"
    {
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

fn inspect(
    batch: &mut Batch,
    request: (String, String, String),
    callsite: Option<CallSite>,
) -> Result<String> {
    batch.authorize()?;
    let (path, manifest_sha, binary_sha) = request;
    hash(&batch.snapshot)?;
    hash(&manifest_sha)?;
    hash(&binary_sha)?;
    let base = path
        .strip_suffix("/MANIFEST.XML")
        .ok_or(Failure::InvalidQuery)?;
    let inventory = batch.inventory()?;
    let manifest = exact(&inventory, &path, &manifest_sha, MAX_MANIFEST)?;
    let hint = callsite
        .map(|site| connection(batch, &inventory, base, site))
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
    Ok(reply.to_string())
}

#[pyfunction]
#[pyo3(signature = (pin, request, session, hooks, *, callsite=None))]
pub(super) fn owned_component(
    py: Python<'_>,
    pin: (String, String),
    request: (String, String, String),
    session: Py<PyAny>,
    hooks: Hooks,
    callsite: Option<CallSite>,
) -> PyResult<String> {
    let mut batch = Batch::new(pin, session, hooks);
    py.detach(|| inspect(&mut batch, request, callsite))
        .map_err(|e| batch.error.unwrap_or_else(|| invalid(py, e)))
}
