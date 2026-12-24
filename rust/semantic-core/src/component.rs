//! Resolve one approved, unpacked Delivery fixture. No executable is opened,
//! loaded or launched. A manifest name can only select an existing Core ref.
use super::{invalid, Batch, Hooks};
use pyo3::prelude::*;
use rentgen_platform_research::{resolve, Error, MAX_BYTES, MAX_MANIFEST};
use rentgen_workbench_runtime::{
    path_key,
    semantic::{hash, Capture, Entry, Failure, Result},
};
use serde_json::json;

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

fn inspect(batch: &mut Batch, request: (String, String, String)) -> Result<String> {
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
    Ok(json!({
        "schema":1, "profile":"owned-delivery-linux-x86_64",
        "project_id":batch.project, "snapshot_id":batch.snapshot,
        "manifest":path, "component":target, "selected":selected,
        "runtime_observed":false, "analyzer_started":false
    })
    .to_string())
}

#[pyfunction]
pub(super) fn owned_component(
    py: Python<'_>,
    pin: (String, String),
    request: (String, String, String),
    session: Py<PyAny>,
    hooks: Hooks,
) -> PyResult<String> {
    let mut batch = Batch::new(pin, session, hooks);
    py.detach(|| inspect(&mut batch, request))
        .map_err(|e| batch.error.unwrap_or_else(|| invalid(py, e)))
}
