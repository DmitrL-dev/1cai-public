//! Unsaved module revisions over one admitted project. The caller supplies
//! authorized bytes again on close. Document text never lives in a handle.
use crate::{path_key, Batch, Edit, Error, Runtime};
use rentgen_workbench_index::{Digest, Index, Key, Revision};
use std::{collections::BTreeMap, sync::Arc};

struct Opened {
    path: Arc<str>,
    key: Key,
    base: Digest,
}

/// Identifies one version of one open document, including after a reopen
/// which reuses the same path, text and editor version number.
#[derive(Clone)]
pub struct Buffer {
    document: Arc<Opened>,
    version: u32,
}

/// Own the runtime so unrelated writes cannot replace a saved base while
/// its facts are shadowed by unsaved text. Drop the session on a scope change.
pub struct Buffers {
    runtime: Runtime,
    open: BTreeMap<Key, Buffer>,
}

impl Buffers {
    pub fn new(runtime: Runtime) -> Self {
        Self {
            runtime,
            open: BTreeMap::new(),
        }
    }

    pub fn index(&self) -> &Index {
        self.runtime.index()
    }

    pub(crate) fn check(&self, buffer: &Buffer) -> Result<(), Error> {
        if self.open.get(&buffer.document.key).is_some_and(|now| {
            Arc::ptr_eq(&now.document, &buffer.document) && now.version == buffer.version
        }) {
            Ok(())
        } else {
            Err(Error::Stale)
        }
    }

    /// Open an existing indexed module. The supplied digest must match the
    /// initial buffer text, which may already differ from the saved module.
    pub fn open(
        &mut self,
        expected: Revision,
        path: &str,
        version: u32,
        content: (Digest, &str),
        active: impl FnMut() -> bool,
    ) -> Result<(Buffer, Batch), Error> {
        let key = path_key(path)?;
        let base = self
            .index()
            .lookup(expected, &key)?
            .ok_or(Error::BadDelta)?
            .0
            .digest;
        if self.open.contains_key(&key) {
            return Err(Error::BadDelta);
        }
        let document = Arc::new(Opened {
            path: path.into(),
            key,
            base,
        });
        self.publish(expected, Buffer { document, version }, content, active)
    }

    /// A failed or cancelled edit leaves both the handle and index usable.
    pub fn change(
        &mut self,
        expected: Revision,
        buffer: &Buffer,
        version: u32,
        content: (Digest, &str),
        active: impl FnMut() -> bool,
    ) -> Result<(Buffer, Batch), Error> {
        self.check(buffer)?;
        if version <= buffer.version {
            return Err(Error::Stale);
        }
        self.publish(
            expected,
            Buffer {
                document: buffer.document.clone(),
                version,
            },
            content,
            active,
        )
    }

    fn publish(
        &mut self,
        expected: Revision,
        next: Buffer,
        content: (Digest, &str),
        active: impl FnMut() -> bool,
    ) -> Result<(Buffer, Batch), Error> {
        let edit = Edit {
            path: &next.document.path,
            content: Some((content.0, Some(content.1))),
        };
        let batch = self.runtime.apply(expected, [edit], active)?;
        self.open.insert(next.document.key.clone(), next.clone());
        Ok((next, batch))
    }

    /// Discard only this edit. Supply the verified module from the original
    /// snapshot. A changed disk file must be handled as a different snapshot.
    pub fn close(
        &mut self,
        expected: Revision,
        buffer: &Buffer,
        saved: &str,
        active: impl FnMut() -> bool,
    ) -> Result<Batch, Error> {
        self.close_many(expected, &[(buffer, saved)], active)
    }

    /// Restore all texts in one index update. Closing one at a time would
    /// expose links between a saved provider and a still dirty caller.
    pub(crate) fn close_many(
        &mut self,
        expected: Revision,
        saved: &[(&Buffer, &str)],
        active: impl FnMut() -> bool,
    ) -> Result<Batch, Error> {
        if saved.is_empty() {
            return Err(Error::BadDelta);
        }
        for (buffer, _) in saved {
            self.check(buffer)?;
        }
        // Runtime checks every pre-edit digest and rejects duplicate paths.
        // No handle is removed until the complete change set is published.
        let edits = saved.iter().map(|(buffer, text)| Edit {
            path: &buffer.document.path,
            content: Some((buffer.document.base, Some(*text))),
        });
        let batch = self.runtime.apply(expected, edits, active)?;
        for (buffer, _) in saved {
            self.open.remove(&buffer.document.key);
        }
        Ok(batch)
    }
}
