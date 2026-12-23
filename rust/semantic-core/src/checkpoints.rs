//! Reuse only the connection of one private Core read. Each checkout
//! starts a new SQLite transaction in the host. Never retain a transaction,
//! principal, decision or catalog row. The host closes us before publishing.
use pyo3::prelude::*;
use std::{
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
    #[staticmethod]
    fn bind_directory(
        chain: Vec<crate::directory::Input>,
    ) -> PyResult<crate::directory::DirectoryChain> {
        crate::directory::DirectoryChain::bind(chain)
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
