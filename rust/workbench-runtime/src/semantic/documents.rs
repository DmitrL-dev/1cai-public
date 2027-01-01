//! Native editor overlays for one already admitted project and snapshot.
//! Handles never carry source text. The host reads through Core again at
//! discard time, and explicitly retires this view when its context changes.
use super::{hash, scope, Failure, Result};
use crate::buffers::{Buffer, Buffers};
use crate::{module_identity::Binding, path_key, revision, Batch, Error, Runtime};
use base64::{engine::general_purpose::STANDARD, Engine};
use rentgen_workbench_index::{Digest, Index, Revision};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Clone)]
pub struct Document {
    handle: Buffer,
    binding: Arc<Binding>,
}

pub struct Session {
    project: String,
    snapshot: String,
    buffers: Option<Buffers>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved<'a> {
    r#ref: revision::Source,
    raw_sha256: String,
    size_bytes: usize,
    encoding: &'a str,
    data: &'a str,
}

fn saved_text(reply: &[u8], binding: &Binding) -> Result<String> {
    let row: Saved<'_> = serde_json::from_slice(reply).map_err(|_| Failure::InvalidSource)?;
    if !row.r#ref.matches(binding) || row.raw_sha256 != binding.sha256 {
        return Err(Failure::RefMismatch);
    }
    if row.size_bytes > 16 * 1024 * 1024 {
        return Err(Failure::Limit);
    }
    if row.encoding != "base64" || row.data.len() != row.size_bytes.div_ceil(3) * 4 {
        return Err(Failure::InvalidSource);
    }
    let bytes = STANDARD
        .decode(row.data)
        .map_err(|_| Failure::InvalidSource)?;
    if bytes.len() != row.size_bytes {
        return Err(Failure::InvalidSource);
    }
    // Buffers::close verifies the actual bytes against the pre-edit digest.
    String::from_utf8(bytes).map_err(|_| Failure::InvalidSource)
}

fn mapped(error: Error) -> Failure {
    match error {
        Error::Stale => Failure::RefMismatch,
        other => other.into(),
    }
}

impl Session {
    /// The host must build the Runtime from this exact, authorized snapshot.
    /// This constructor checks scope. It cannot authorize access to Core.
    pub fn new(registry: &str, project: &str, snapshot: &str, runtime: Runtime) -> Result<Self> {
        if !revision::uuid(project)
            || !revision::hash(snapshot)
            || runtime.index().revision().scope != scope(registry, project)
        {
            return Err(Failure::RefMismatch);
        }
        Ok(Self {
            project: project.into(),
            snapshot: snapshot.into(),
            buffers: Some(Buffers::new(runtime)),
        })
    }

    pub fn index(&self) -> Result<&Index> {
        self.buffers
            .as_ref()
            .map(Buffers::index)
            .ok_or(Failure::Access)
    }

    /// Never reuse an index or handle after a new grant or snapshot selection.
    pub fn retire(&mut self) {
        self.buffers = None;
    }

    pub fn open(
        &mut self,
        expected: Revision,
        binding: &Binding,
        version: u32,
        current: (Digest, &str),
        active: impl FnMut() -> bool,
    ) -> Result<(Document, Batch)> {
        let buffers = self.buffers.as_mut().ok_or(Failure::Access)?;
        if !binding.valid()
            || binding.project_id != self.project
            || binding.snapshot != self.snapshot
        {
            return Err(Failure::RefMismatch);
        }
        let path = path_key(&binding.path)?;
        let (original, _) = buffers
            .index()
            .lookup(expected, &path)
            .map_err(mapped)?
            .ok_or(Failure::SourceNotFound)?;
        if original.digest != hash(&binding.sha256)? {
            return Err(Failure::RefMismatch);
        }
        let (handle, batch) = buffers
            .open(expected, &binding.path, version, current, active)
            .map_err(mapped)?;
        Ok((
            Document {
                handle,
                binding: Arc::new(binding.clone()),
            },
            batch,
        ))
    }

    pub fn change(
        &mut self,
        expected: Revision,
        document: &Document,
        version: u32,
        current: (Digest, &str),
        active: impl FnMut() -> bool,
    ) -> Result<(Document, Batch)> {
        let buffers = self.buffers.as_mut().ok_or(Failure::Access)?;
        let (handle, batch) = buffers
            .change(expected, &document.handle, version, current, active)
            .map_err(mapped)?;
        Ok((
            Document {
                handle,
                binding: document.binding.clone(),
            },
            batch,
        ))
    }

    /// Request only the exact retained module. The callback returns the result
    /// object of a freshly completed source-read --base64. It must report
    /// access loss as Failure::Access, even if cancellation raced the denial.
    pub fn discard(
        &mut self,
        expected: Revision,
        document: &Document,
        read: impl FnOnce(&Binding) -> Result<Vec<u8>>,
        mut active: impl FnMut() -> bool,
    ) -> Result<Batch> {
        let buffers = self.buffers.as_mut().ok_or(Failure::Access)?;
        buffers.check(&document.handle).map_err(mapped)?;
        if buffers.index().revision() != expected {
            return Err(Failure::RefMismatch);
        }
        if !active() {
            return Err(Failure::Cancelled);
        }
        let reply = match read(&document.binding) {
            Err(Failure::Access) => {
                self.retire();
                return Err(Failure::Access);
            }
            result => result?,
        };
        if !active() {
            return Err(Failure::Cancelled);
        }
        let text = saved_text(&reply, &document.binding)?;
        buffers
            .close(expected, &document.handle, &text, active)
            .map_err(mapped)
    }
}
