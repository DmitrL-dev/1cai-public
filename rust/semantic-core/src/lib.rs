//! Optional, in-process Rust consumer of one authorized Core read session.
#![forbid(unsafe_code)]
#[cfg(unix)]
mod checkpoints;
mod component;
#[cfg(unix)]
mod directory;
mod git_base;
#[cfg(unix)]
mod inventory;

use pyo3::{prelude::*, types::PyBytes};
use rentgen_workbench_runtime::{
    path_key,
    semantic::{
        hash, identity::Request as IdentityRequest, scope, text, validate_hash, BatchOutput,
        Capture, Entry, Failure, Query, Request, Result,
    },
    source_path,
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::{Duration, Instant},
};

type Selection = (String, Option<String>, Option<String>, usize);
type MetadataSelection = (Option<String>, Option<String>, Option<String>, usize);
type Hooks = (Py<PyAny>, Py<PyAny>, Py<PyAny>);

/// The original, typed SourceRefs live exactly as long as this request. No
/// guessed path can reach the reader, even through a corrupt on-disk image.
struct Batch {
    project: String,
    snapshot: String,
    session: Py<PyAny>,
    exit: Py<PyAny>,
    authorize: Py<PyAny>,
    cancelled: Py<PyAny>,
    refs: HashMap<String, Py<PyAny>>,
    error: Option<PyErr>,
    deadline: Instant,
}

fn invalid(py: Python<'_>, error: Failure) -> PyErr {
    let (code, message) = match error {
        Failure::InvalidQuery => (
            "INVALID_QUERY_OPTIONS",
            "Invalid semantic query or selection",
        ),
        Failure::InvalidSource | Failure::InvalidForm => (
            "SEMANTIC_INVALID_SOURCE",
            "Invalid source identity, encoding or form",
        ),
        Failure::Cancelled => ("OPERATION_INTERRUPTED", "Semantic query cancelled"),
        Failure::Access => ("PROJECT_ACCESS_UNAVAILABLE", "Snapshot read unavailable"),
        Failure::RefMismatch => (
            "SOURCE_REF_MISMATCH",
            "Reference does not match the selected snapshot",
        ),
        Failure::SourceNotFound => ("SOURCE_NOT_FOUND", "Source is absent from this snapshot"),
        Failure::Busy => ("SEMANTIC_BUSY", "Semantic cache is busy"),
        Failure::Limit => ("SEMANTIC_LIMIT_EXCEEDED", "Semantic query limit exceeded"),
        Failure::Corrupt | Failure::Storage => {
            ("SEMANTIC_CACHE_UNAVAILABLE", "Semantic cache unavailable")
        }
    };
    py.import("rentgen_core.errors")
        .and_then(|m| m.getattr("CoreError"))
        .and_then(|class| class.call1((code, message)))
        .map(PyErr::from_value)
        .unwrap_or_else(|e| e)
}

impl Batch {
    fn new(pin: (String, String), session: Py<PyAny>, hooks: Hooks) -> Self {
        let (project, snapshot) = pin;
        let (exit, authorize, cancelled) = hooks;
        Self {
            project,
            snapshot,
            session,
            exit,
            authorize,
            cancelled,
            refs: HashMap::new(),
            error: None,
            deadline: Instant::now() + Duration::from_secs(90),
        }
    }

    fn core<T>(
        &mut self,
        operation: impl FnOnce(&mut Self, Python<'_>) -> PyResult<T>,
    ) -> Result<T> {
        Python::attach(|py| operation(self, py)).map_err(|e| {
            self.error = Some(e);
            Failure::Access
        })
    }

    fn entries(
        &mut self,
        py: Python<'_>,
        requested: Option<&HashSet<String>>,
    ) -> PyResult<Vec<Entry>> {
        let rows = self.session.bind(py).call_method0("entries")?;
        let len = rows.len()?;
        if len > 100_000 {
            return Err(invalid(py, Failure::Limit));
        }
        // For source batches keep only the original references that can
        // reach read_source. Peers still count towards the total and must be
        // unique across the whole capture. The two sets are disjoint by path.
        let wanted = requested.map_or(len, |paths| len.min(paths.len()));
        let mut files = Vec::with_capacity(wanted);
        let mut peers = HashSet::with_capacity(len - wanted);
        for row in rows.try_iter()? {
            let row = row?;
            let source = row.getattr("ref")?;
            let pin = source.getattr("snapshot")?;
            // Borrow the Python strings only within this call. The admitted path
            // owns its bytes before we query the next attribute or retain a ref.
            let path = source_path(
                source.getattr("layer_id")?.extract::<&str>()?,
                source.getattr("relative_path")?.extract::<&str>()?,
            )
            .map_err(|_| invalid(py, Failure::InvalidSource))?;
            if !pin.getattr("project_id")?.eq(self.project.as_str())?
                || !pin.getattr("snapshot_id")?.eq(self.snapshot.as_str())?
                || !pin.getattr("manifest_hash")?.eq(self.snapshot.as_str())?
                || files.len() + peers.len() == len
            {
                return Err(invalid(py, Failure::InvalidSource));
            }
            let kept_path = if requested.is_some_and(|paths| !paths.contains(&path)) {
                // Keep all bytes for exact duplicate detection, but the peer
                // table never appends to a path and needs no capacity field.
                if !peers.insert(path.into_boxed_str()) {
                    return Err(invalid(py, Failure::InvalidSource));
                }
                None
            } else {
                if self.refs.contains_key(&path) {
                    return Err(invalid(py, Failure::InvalidSource));
                }
                Some(path)
            };
            let raw = source.getattr("raw_sha256")?;
            let text = raw.extract::<&str>()?;
            let selected = if let Some(path) = kept_path {
                Some((path, hash(text).map_err(|e| invalid(py, e))?))
            } else {
                validate_hash(text).map_err(|e| invalid(py, e))?;
                None
            };
            let size = row.getattr("size_bytes")?.extract()?;
            if let Some((path, sha)) = selected {
                self.refs.insert(path.clone(), source.unbind());
                files.push(Entry { path, sha, size });
            }
        }
        if files.len() + peers.len() != len {
            return Err(invalid(py, Failure::InvalidSource));
        }
        Ok(files)
    }
}

impl Capture for Batch {
    fn page_bytes(&self) -> usize {
        // The SDK sends the same payload as structured JSON and escaped
        // text in one 2 MiB frame. Leave room for quotes and the envelope.
        512 * 1024
    }

    fn active(&self) -> bool {
        Instant::now() < self.deadline
            && Python::attach(|py| {
                matches!(
                    self.cancelled.call0(py).and_then(|v| v.extract::<bool>(py)),
                    Ok(false)
                )
            })
    }

    fn authorize(&mut self) -> Result<()> {
        self.core(|this, py| this.authorize.call0(py).map(drop))?;
        if !self.active() {
            return Err(Failure::Cancelled);
        }
        Ok(())
    }

    fn inventory(&mut self) -> Result<Vec<Entry>> {
        self.core(|this, py| this.entries(py, None))
    }

    fn batch_inventory(&mut self, paths: &HashSet<String>) -> Result<Vec<Entry>> {
        self.core(|this, py| this.entries(py, Some(paths)))
    }

    fn read(&mut self, entry: &Entry) -> Result<Vec<u8>> {
        self.with_bytes(entry, |data| Ok(data.to_owned()))
    }

    fn with_bytes<T: Send>(
        &mut self,
        entry: &Entry,
        inspect: impl FnOnce(&[u8]) -> Result<T> + Send,
    ) -> Result<T> {
        self.core(|this, py| {
            let source = this
                .refs
                .get(&entry.path)
                .ok_or_else(|| invalid(py, Failure::InvalidSource))?;
            let raw = this
                .session
                .bind(py)
                .call_method1("read_source", (source.bind(py),))?;
            let data = raw.cast::<PyBytes>()?.as_bytes();
            if data.len() != entry.size {
                return Err(invalid(py, Failure::InvalidSource));
            }
            // raw keeps the immutable PyBytes alive across detach. Neither
            // the GIL nor an extra full-sized Vec is needed for hashing.
            Ok(py.detach(|| inspect(data)))
        })?
    }

    fn finish(&mut self) -> Result<()> {
        self.core(|this, py| {
            this.refs.clear();
            this.session.bind(py).call_method0("checkpoint")?;
            this.exit.call0(py).map(drop)
        })
    }
}

fn selection(args: &Selection) -> Result<Query<'_>> {
    let (command, path, name, offset) = args;
    if *offset > 3_000_000
        || path.as_deref().is_some_and(|p| path_key(p).is_err())
        || name
            .as_deref()
            .is_some_and(|s| s.trim().is_empty() || s.len() > 1024 || s.contains('\0'))
    {
        return Err(Failure::InvalidQuery);
    }
    match (command.as_str(), path.as_deref(), name.as_deref()) {
        ("summary", None, None) if *offset == 0 => Ok(Query::Summary),
        ("handlers", None, None) => Ok(Query::Handlers),
        ("unlinked", None, None) => Ok(Query::Unlinked),
        ("dynamic", None, None) => Ok(Query::Dynamic),
        ("module", Some(path), None) => Ok(Query::Module(path)),
        ("definitions", None, Some(name)) => Ok(Query::Definitions(name)),
        ("references", Some(path), Some(name)) => Ok(Query::References(path, name)),
        _ => Err(Failure::InvalidQuery),
    }
}

#[pyfunction]
fn query(
    py: Python<'_>,
    paths: (String, String),
    pin: (String, String),
    args: Selection,
    session: Py<PyAny>,
    hooks: Hooks,
) -> PyResult<String> {
    let (registry, cache) = paths;
    let (project, snapshot) = pin;
    if !Path::new(&registry).is_absolute() || !Path::new(&cache).is_absolute() {
        return Err(invalid(py, Failure::InvalidQuery));
    }
    let scope = scope(&registry, &project);
    let cache = Path::new(&cache);
    let pinned = hash(&snapshot).map_err(|e| invalid(py, e))?;
    let mut batch = Batch::new((project, snapshot), session, hooks);
    // Stay on Core's owner thread. Other MCP calls can handle cancellation
    // and permission changes while Rust parses, binds and serializes.
    py.detach(|| {
        if args.0 == "text" && args.1.is_none() {
            let request = text::Request {
                cache,
                scope,
                snapshot: pinned,
                name: args.2.as_deref().ok_or(Failure::InvalidQuery)?,
                offset: args.3,
            };
            return serde_json::to_string(&request.run(&mut batch)?).map_err(|_| Failure::Limit);
        }
        let request = Request {
            cache,
            scope,
            snapshot: pinned,
            query: selection(&args)?,
            offset: args.3,
        };
        let reply = request.run(&mut batch)?;
        serde_json::to_string(&reply).map_err(|_| Failure::Limit)
    })
    .map_err(|e| batch.error.unwrap_or_else(|| invalid(py, e)))
}

#[pyfunction]
fn metadata(
    py: Python<'_>,
    paths: (String, String),
    pin: (String, String),
    args: MetadataSelection,
    layers: Vec<(String, String)>,
    session: Py<PyAny>,
    hooks: Hooks,
) -> PyResult<String> {
    use rentgen_workbench_runtime::semantic::metadata::Request;
    let (registry, cache) = paths;
    if !Path::new(&registry).is_absolute() || !Path::new(&cache).is_absolute() {
        return Err(invalid(py, Failure::InvalidQuery));
    }
    let request = Request {
        cache: Path::new(&cache),
        scope: scope(&registry, &pin.0),
        snapshot: hash(&pin.1).map_err(|e| invalid(py, e))?,
        layers: &layers,
        name: args.0.as_deref().unwrap_or(""),
        layer: args.1.as_deref(),
        kind: args.2.as_deref(),
        offset: args.3,
    };
    let mut batch = Batch::new(pin, session, hooks);
    py.detach(|| {
        let page = request.run(&mut batch)?;
        serde_json::to_string(&page).map_err(|_| Failure::Limit)
    })
    .map_err(|e| batch.error.unwrap_or_else(|| invalid(py, e)))
}

fn identity_request<'a>(
    paths: &'a (String, String),
    pin: &'a (String, String),
    layers: &'a [(String, String)],
    path: &'a str,
) -> Result<IdentityRequest<'a>> {
    let (registry, cache) = paths;
    if !Path::new(registry).is_absolute() || !Path::new(cache).is_absolute() {
        return Err(Failure::InvalidQuery);
    }
    Ok(IdentityRequest {
        cache: Path::new(cache),
        scope: scope(registry, &pin.0),
        project: &pin.0,
        snapshot: hash(&pin.1)?,
        layers,
        path,
    })
}

#[pyfunction]
fn identity(
    py: Python<'_>,
    paths: (String, String),
    pin: (String, String),
    args: Selection,
    layers: Vec<(String, String)>,
    session: Py<PyAny>,
    hooks: Hooks,
) -> PyResult<String> {
    let (query, Some(path), None, 0) = args else {
        return Err(invalid(py, Failure::InvalidQuery));
    };
    if !matches!(query.as_str(), "identity" | "inputs") {
        return Err(invalid(py, Failure::InvalidQuery));
    }
    let request = identity_request(&paths, &pin, &layers, &path).map_err(|e| invalid(py, e))?;
    let mut batch = Batch::new(pin.clone(), session, hooks);
    py.detach(|| {
        let reply = if query == "inputs" {
            request.verify_inputs(&mut batch)?
        } else {
            request.run(&mut batch)?
        };
        serde_json::to_string(&reply).map_err(|_| Failure::Limit)
    })
    .map_err(|e| batch.error.unwrap_or_else(|| invalid(py, e)))
}

fn output(mcp: bool, id: Option<&str>) -> Result<BatchOutput<'_>> {
    match (mcp, id) {
        (true, None) => Ok(BatchOutput::Mcp),
        (false, None) => Ok(BatchOutput::Page),
        (false, Some(id)) => Ok(BatchOutput::Cli(id)),
        (true, Some(_)) => Err(Failure::InvalidQuery),
    }
}

#[pyfunction(signature=(paths, pin, selection, layers, session, hooks, *, verify_inputs=false))]
#[expect(
    clippy::too_many_arguments,
    reason = "Preserve ABI 1 positional arguments"
)]
fn module_source(
    py: Python<'_>,
    paths: (String, String),
    pin: (String, String),
    selection: (String, bool, Option<String>),
    layers: Vec<(String, String)>,
    session: Py<PyAny>,
    hooks: Hooks,
    verify_inputs: bool,
) -> PyResult<Py<PyBytes>> {
    let (path, mcp, id) = selection;
    let output = output(mcp, id.as_deref()).map_err(|e| invalid(py, e))?;
    let request = identity_request(&paths, &pin, &layers, &path).map_err(|e| invalid(py, e))?;
    let mut batch = Batch::new(pin.clone(), session, hooks);
    let bytes = py
        .detach(|| {
            if verify_inputs {
                request.verified_module_source(&mut batch, output)
            } else {
                request.module_source(&mut batch, output)
            }
        })
        .map_err(|e| batch.error.unwrap_or_else(|| invalid(py, e)))?;
    Ok(PyBytes::new(py, &bytes).unbind())
}

#[pyfunction]
fn sources(
    py: Python<'_>,
    registry: String,
    pin: (String, String),
    refs: String,
    route: (bool, Option<String>),
    session: Py<PyAny>,
    hooks: Hooks,
) -> PyResult<Py<PyBytes>> {
    let mut batch = Batch::new(pin.clone(), session, hooks);
    let output = output(route.0, route.1.as_deref()).map_err(|e| invalid(py, e))?;
    let source = &mut batch;
    let plan = match py.detach(move || output.prepare(source, &registry, &pin.0, &pin.1, &refs)) {
        Ok(plan) => plan,
        Err(e) => return Err(batch.error.take().unwrap_or_else(|| invalid(py, e))),
    };
    // Python owns the only full frame. new_with discards it if the callback
    // fails. Neither partial data nor the writable buffer enters Python code.
    PyBytes::new_with(py, plan.frame_len(), |dst| {
        let (owner, result) = py.detach(move || plan.write_into(dst));
        result.map_err(|e| owner.error.take().unwrap_or_else(|| invalid(py, e)))
    })
    .map(Bound::unbind)
}

/// Keep retained paths and log bytes inside Core. Only the small Rust
/// comparison result can cross the outer command boundary.
#[pyfunction]
fn bind_compile(
    py: Python<'_>,
    pin: (String, String, String),
    selected: (String, u64, String),
    receipt: &[u8],
    input: &[u8],
) -> PyResult<String> {
    rentgen_workbench_runtime::revision::compile::bind_launch(
        &pin.0,
        &pin.1,
        &pin.2,
        (&selected.0, selected.1, &selected.2),
        receipt,
        input,
    )
    .map(|v| v.to_string())
    .map_err(|e| invalid(py, e))
}

#[pyfunction]
#[pyo3(signature=(pin,selection,layers,documents,session,callbacks,expected_save=None))]
#[allow(clippy::too_many_arguments)] // Keep the six positional v1 arguments and PyO3's implicit Python token.
fn compile_inputs(
    py: Python<'_>,
    pin: (String, String),
    selection: (String, u64, String, String),
    layers: Vec<(String, String, String)>,
    documents: (&[u8], &[u8], &[u8]),
    session: Py<PyAny>,
    callbacks: (Hooks, Py<PyAny>),
    expected_save: Option<String>,
) -> PyResult<String> {
    use rentgen_workbench_runtime::revision::compile::Check;
    let (draft, revision, run, executable_sha256) = selection;
    let request = Check {
        project: &pin.0,
        snapshot: &pin.1,
        draft: &draft,
        revision,
        run: &run,
        executable_sha256: &executable_sha256,
        layers: &layers,
    };
    let (hooks, inspect) = callbacks;
    let mut batch = Batch::new(pin.clone(), session, hooks);
    let mut retained_error = None;
    let (receipt, proposal, record) = documents;
    py.detach(|| {
        request.verify_save(
            &mut batch,
            receipt,
            proposal,
            record,
            expected_save.as_deref(),
            |before, after| {
                Python::attach(|py| {
                    inspect
                        .call1(py, (PyBytes::new(py, before), PyBytes::new(py, after)))?
                        .extract::<String>(py)
                })
                .map_err(|e| {
                    retained_error = Some(e);
                    Failure::Access
                })
            },
        )
    })
    .map(|value| value.to_string())
    .map_err(|e| {
        retained_error
            .or(batch.error)
            .unwrap_or_else(|| invalid(py, e))
    })
}

#[pymodule]
fn _rentgen_semantic(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("ABI", 1_u32)?;
    m.add("RETAINED_INPUTS_SCHEMA", 1_u32)?;
    m.add("UNLINKED_SCHEMA", 1_u32)?;
    m.add("OWNED_TEMPLATE_SCHEMA", 1_u32)?;
    m.add("OWNED_ARCHIVE_SCHEMA", 1_u32)?;
    m.add("OWNED_REVIEW_SCHEMA", 1_u32)?;
    m.add("OWNED_EXPLANATION_SCHEMA", 1_u32)?;
    m.add("OWNED_REOPEN_SCHEMA", 1_u32)?;
    m.add("GIT_MERGE_BASE_SCHEMA", 2_u32)?;
    m.add("GIT_PLAN_SCHEMA", 3_u32)?;
    m.add("GIT_MODULE_REVIEW_SCHEMA", 1_u32)?;
    m.add("GIT_MODULE_MOVES_SCHEMA", 1_u32)?;
    m.add("GIT_DESCRIPTOR_REVIEW_SCHEMA", 1_u32)?;
    m.add("GIT_LAYER_MOVES_SCHEMA", 1_u32)?;
    #[cfg(unix)]
    m.add_class::<checkpoints::Checkpoints>()?;
    m.add_function(wrap_pyfunction!(metadata, m)?)?;
    m.add_function(wrap_pyfunction!(component::owned_component, m)?)?;
    m.add_function(wrap_pyfunction!(component::owned_archive, m)?)?;
    m.add_function(wrap_pyfunction!(component::owned_selection, m)?)?;
    m.add_function(wrap_pyfunction!(component::owned_review, m)?)?;
    m.add_function(wrap_pyfunction!(identity, m)?)?;
    m.add_function(wrap_pyfunction!(git_base::git_base, m)?)?;
    m.add_function(wrap_pyfunction!(module_source, m)?)?;
    m.add_function(wrap_pyfunction!(compile_inputs, m)?)?;
    m.add_function(wrap_pyfunction!(bind_compile, m)?)?;
    m.add_function(wrap_pyfunction!(sources, m)?)?;
    m.add_function(wrap_pyfunction!(query, m)?)
}
