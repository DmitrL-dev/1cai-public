//! Reuse only the connection of one private Core read. Each checkout
//! starts a new SQLite transaction in the host. Never retain a transaction,
//! principal, decision or catalog row. The host closes us before publishing.
use pyo3::{
    prelude::*,
    types::{PyBytes, PyDict, PyInt, PyString, PyTuple},
};
use rentgen_workbench_runtime::{digest, semantic::Failure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[derive(Debug, PartialEq, Eq)]
struct FileId {
    device: u64,
    inode: u64,
    mode: u32,
    uid: u32,
    gid: u32,
}

impl FileId {
    fn read(path: &Path, dir: bool) -> Option<Self> {
        let f = fs::symlink_metadata(path).ok()?;
        if !(if dir {
            f.is_dir()
        } else {
            f.is_file() && f.nlink() == 1
        }) {
            return None;
        }
        // Contents and timestamps can legitimately change on concurrent
        // writes. The name must still identify the original private file.
        Some(Self {
            device: f.dev(),
            inode: f.ino(),
            mode: f.mode(),
            uid: f.uid(),
            gid: f.gid(),
        })
    }
}

#[derive(PartialEq, Eq)]
struct Binding {
    root: FileId,
    db: FileId,
    wal: FileId,
    shm: FileId,
}

impl Binding {
    fn observe(path: &Path) -> Option<Self> {
        let sidecar = |suffix: &str| {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            FileId::read(Path::new(&name), false)
        };
        Some(Self {
            root: FileId::read(path.parent()?, true)?,
            db: FileId::read(path, false)?,
            wal: sidecar("-wal")?,
            shm: sidecar("-shm")?,
        })
    }
}

fn unavailable(py: Python<'_>) -> PyErr {
    py.import("rentgen_core.errors")
        .and_then(|m| m.getattr("CoreError"))
        .and_then(|class| class.call1(("STATE_UNAVAILABLE", "State reader binding changed")))
        .map(PyErr::from_value)
        .unwrap_or_else(|e| e)
}

/// Immutable per-request storage hints. No source, permission or open handle
/// survives the session. A component filename is only known after XML parsing,
/// so keep matching bytes in its exact parent directory until that check.
#[pyclass(frozen, module = "_rentgen_semantic")]
pub(super) struct Retention {
    paths: BTreeMap<String, BTreeSet<String>>,
    sibling: Option<(String, String, String)>,
}

#[pymethods]
impl Retention {
    fn __call__(&self, layer: &str, path: &str, sha: &str) -> bool {
        self.paths
            .get(layer)
            .is_some_and(|paths| paths.contains(path))
            || self
                .sibling
                .as_ref()
                .is_some_and(|(owner, parent, digest)| {
                    owner == layer
                        && digest == sha
                        && path.rsplit_once('/').map_or("", |p| p.0) == parent
                })
    }
}

#[pyclass(unsendable, module = "_rentgen_semantic")]
pub(super) struct Checkpoints {
    owner: u32,
    path: PathBuf,
    binding: Option<Binding>,
    connection: Option<Py<PyAny>>,
    busy: bool,
    closed: bool,
}

impl Checkpoints {
    fn validate(&self, py: Python<'_>) -> PyResult<()> {
        if self.owner != std::process::id() || self.closed {
            return Err(unavailable(py));
        }
        if let Some(binding) = &self.binding {
            if Some(binding) != Binding::observe(&self.path).as_ref() {
                return Err(unavailable(py));
            }
        }
        Ok(())
    }

    fn dispose(&mut self, py: Python<'_>) -> PyResult<()> {
        if let Some(conn) = self.connection.take() {
            conn.call_method0(py, "close")?;
        }
        Ok(())
    }
}

#[pymethods]
impl Checkpoints {
    /// Select one facade operation. Each call owns a complete verified POSIX
    /// session. No open handle or pending decision may escape this boundary.
    #[staticmethod]
    #[pyo3(signature=(sources, binding, authorize, *, page=None, reference=None, layer=None, path=None))]
    fn source_request<'py>(
        sources: &Bound<'py, PyAny>,
        binding: &Bound<'py, PyTuple>,
        authorize: &Bound<'py, PyAny>,
        page: Option<&Bound<'py, PyDict>>,
        reference: Option<&Bound<'py, PyAny>>,
        layer: Option<&Bound<'py, PyAny>>,
        path: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = sources.py();
        let wrong = || crate::invalid(py, Failure::RefMismatch);
        let snapshot = binding.get_item(1)?.getattr("snapshot")?;
        if !sources.getattr("snapshot")?.eq(&snapshot)? {
            return Err(wrong());
        }
        let result = match (page, reference, layer, path) {
            (Some(filters), None, None, None) => {
                let result = sources.call_method("list_entries", (), Some(filters))?;
                let entries = result.getattr("entries")?;
                for entry in entries.cast::<PyTuple>()?.iter() {
                    if !entry.getattr("ref")?.getattr("snapshot")?.eq(&snapshot)? {
                        return Err(wrong());
                    }
                }
                result
            }
            (None, None, Some(layer), Some(path)) => {
                let result = sources.call_method1("read_path", (layer, path))?;
                let selected = result.cast::<PyTuple>()?.get_item(0)?;
                if !selected.getattr("layer_id")?.eq(layer)?
                    || !selected.getattr("relative_path")?.eq(path)?
                {
                    return Err(wrong());
                }
                result
            }
            (None, Some(reference), None, None) => {
                let bytes = sources.call_method1("read_source", (reference,))?;
                PyTuple::new(py, [reference.clone(), bytes])?.into_any()
            }
            _ => return Err(crate::invalid(py, Failure::InvalidQuery)),
        };
        if page.is_none() {
            let pair = result.cast::<PyTuple>()?;
            let selected = pair.get_item(0)?;
            let bytes = pair.get_item(1)?;
            let expected = crate::hash(&selected.getattr("raw_sha256")?.extract::<String>()?)
                .map_err(|_| wrong())?;
            if !selected.getattr("snapshot")?.eq(&snapshot)?
                || digest(bytes.cast::<PyBytes>()?.as_bytes()) != expected
            {
                return Err(wrong());
            }
        }
        // The callback reopens the authorization transaction *after* the
        // session, its descriptors and its private state reader have closed.
        if sources.getattr("_busy")?.extract::<bool>()? || !binding.eq(authorize.call0()?)? {
            return Err(wrong());
        }
        Ok(result)
    }

    #[staticmethod]
    fn snapshot_inventory() -> crate::inventory::Inventory {
        crate::inventory::Inventory::default()
    }

    #[staticmethod]
    fn batch_retention(refs: &str) -> Option<Retention> {
        let mut paths = BTreeMap::<String, BTreeSet<String>>::new();
        for (layer, path) in rentgen_workbench_runtime::semantic::batch_paths(refs).ok()? {
            paths.entry(layer).or_default().insert(path);
        }
        Some(Retention {
            paths,
            sibling: None,
        })
    }

    #[staticmethod]
    #[pyo3(signature=(request, site=None, *, include_template=false, archived=false))]
    fn component_retention(
        request: (String, String, String),
        site: Option<(String, String, u32, u32)>,
        include_template: bool,
        archived: bool,
    ) -> Option<Retention> {
        let (manifest, _, digest) = request;
        let (layer, file) = manifest.split_once('/')?;
        let parent = file.rsplit_once('/').map_or("", |p| p.0);
        let mut paths = BTreeMap::<String, BTreeSet<String>>::new();
        paths.entry(layer.into()).or_default().insert(file.into());
        if include_template {
            let selected = paths.get_mut(layer)?;
            selected.extend(crate::component::TEMPLATES.map(String::from));
        }
        if let Some((caller, ..)) = site {
            let (owner, path) = caller.split_once('/')?;
            paths.entry(owner.into()).or_default().insert(path.into());
        }
        Some(Retention {
            paths,
            sibling: (!archived).then(|| (layer.into(), parent.into(), digest)),
        })
    }

    /// The host still copies, authenticates and charges every file. Only the
    /// lifetime of the resulting bytes changes. Never invoke a selector's
    /// custom equality before the normal authorization and path checks.
    #[staticmethod]
    fn retain_source(
        selection: &Bound<'_, PyAny>,
        layer: &Bound<'_, PyString>,
        path: &Bound<'_, PyString>,
    ) -> PyResult<bool> {
        if !selection.is_exact_instance_of::<PyTuple>() {
            return Ok(true);
        }
        let keys = selection.cast::<PyTuple>()?;
        match keys.len() {
            0 => Ok(false),
            2 => {
                let wanted_layer = keys.get_item(0)?;
                let wanted_path = keys.get_item(1)?;
                if !wanted_layer.is_exact_instance_of::<PyString>()
                    || !wanted_path.is_exact_instance_of::<PyString>()
                {
                    return Ok(true);
                }
                Ok(wanted_layer.eq(layer)? && wanted_path.eq(path)?)
            }
            _ => Ok(true),
        }
    }

    /// Compare every column from the *current* read transaction with the
    /// session's previously decoded row. Never retain that row here. On any
    /// difference the host runs its usual decoder on these exact values.
    #[staticmethod]
    fn same_catalog(
        project: &Bound<'_, PyAny>,
        snapshot: &Bound<'_, PyAny>,
        previous: &Bound<'_, PyAny>,
        row: &Bound<'_, PyAny>,
    ) -> PyResult<bool> {
        if !row.is_exact_instance_of::<PyTuple>() {
            return Ok(false);
        }
        let row = row.cast::<PyTuple>()?;
        if row.len() != 6 {
            return Ok(false);
        }
        let reference = previous.getattr("snapshot")?;
        let text = |a: &Bound<'_, PyAny>, b: &Bound<'_, PyAny>| -> PyResult<bool> {
            Ok(a.is_exact_instance_of::<PyString>()
                && b.is_exact_instance_of::<PyString>()
                && a.eq(b)?)
        };
        if !text(project, &reference.getattr("project_id")?)?
            || !text(snapshot, &reference.getattr("snapshot_id")?)?
            || !text(snapshot, &row.get_item(0)?)?
            || !text(snapshot, &reference.getattr("manifest_hash")?)?
        {
            return Ok(false);
        }
        let version = row.get_item(4)?;
        let expected = previous.getattr("manifest_version")?;
        if !version.is_exact_instance_of::<PyInt>()
            || !expected.is_exact_instance_of::<PyInt>()
            || !version.eq(expected)?
        {
            return Ok(false);
        }
        for (position, key) in [
            (1, "source_digest"),
            (2, "graph_hash"),
            (3, "generation_relpath"),
            (5, "published_at"),
        ] {
            if !text(&row.get_item(position)?, &previous.getattr(key)?)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    #[staticmethod]
    fn bind_directory(
        chain: Vec<crate::directory::Input>,
    ) -> PyResult<crate::directory::DirectoryChain> {
        crate::directory::DirectoryChain::bind(chain)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[staticmethod]
    fn bind_snapshot_directory(
        chain: Vec<crate::directory::Input>,
    ) -> PyResult<crate::directory::SnapshotChain> {
        Self::bind_directory(chain).map(crate::directory::SnapshotChain)
    }

    #[new]
    fn new(path: PathBuf) -> Self {
        Self {
            owner: std::process::id(),
            path,
            binding: None,
            connection: None,
            busy: false,
            closed: false,
        }
    }

    fn checkout(
        &mut self,
        py: Python<'_>,
        path: &Bound<'_, PyAny>,
        connect: &Bound<'_, PyAny>,
    ) -> PyResult<Py<PyAny>> {
        if self.busy || !self.path.is_absolute() || path.extract::<PathBuf>()? != self.path {
            return Err(unavailable(py));
        }
        self.validate(py)?;
        self.busy = true;
        if let Some(conn) = &self.connection {
            if conn.bind(py).getattr("in_transaction")?.is_truthy()? {
                return Err(unavailable(py));
            }
            return Ok(conn.clone_ref(py));
        }
        let root = self.path.parent().and_then(|p| FileId::read(p, true));
        let db = FileId::read(&self.path, false);
        let conn = connect.call1((path, false))?;
        self.connection = Some(conn.clone().unbind());
        // Open SQLite's WAL handles before observing their namespace. A
        // non-WAL state retains ordinary one-connection-per-check behavior.
        let journal: String = conn
            .call_method1("execute", ("PRAGMA main.journal_mode",))?
            .call_method0("fetchone")?
            .get_item(0)?
            .extract()?;
        if journal == "wal" {
            let binding = Binding::observe(&self.path).ok_or_else(|| unavailable(py))?;
            if root.as_ref() != Some(&binding.root) || db.as_ref() != Some(&binding.db) {
                return Err(unavailable(py));
            }
            self.binding = Some(binding);
        }
        Ok(conn.unbind())
    }

    fn release(&mut self, py: Python<'_>) -> PyResult<()> {
        if !self.busy || self.connection.is_none() {
            return Err(unavailable(py));
        }
        self.validate(py)?;
        if self.binding.is_none() {
            self.dispose(py)?;
        }
        self.busy = false;
        Ok(())
    }

    fn close(&mut self, py: Python<'_>) -> PyResult<()> {
        if self.owner != std::process::id() {
            return Err(unavailable(py));
        }
        if self.closed {
            return Ok(());
        }
        let result = self.validate(py);
        self.closed = true;
        self.dispose(py)?;
        result
    }
}
