//! Native read model over an authorized, complete Core inventory. Rebind
//! cached lexical facts against the selected snapshot, never the previous one.
#![forbid(unsafe_code)]
mod batch;
mod codec;
mod descriptors;
pub mod documents;
mod forms;
pub mod identity;
pub mod metadata;
mod query;
mod store;
#[cfg(test)]
mod tests;
pub mod text;
mod unlinked;

use crate::{digest, module, path_key};
pub use batch::{batch_paths, read_batch, BatchOutput};
pub use query::{Query, Reply};
use rentgen_workbench_index::{Changes, Digest, Index, Key, Limits};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};
use store::Store;

const MAX_FILES: usize = 100_000;
const LIMITS: Limits = Limits {
    modules: 36_000,
    facts: 3_000_000,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Access,
    Busy,
    Cancelled,
    Corrupt,
    InvalidForm,
    InvalidSource,
    InvalidQuery,
    RefMismatch,
    SourceNotFound,
    Limit,
    Storage,
}
impl From<std::io::Error> for Failure {
    fn from(_: std::io::Error) -> Self {
        Self::Storage
    }
}
impl From<crate::Error> for Failure {
    fn from(e: crate::Error) -> Self {
        match e {
            crate::Error::Capacity => Self::Limit,
            crate::Error::Cancelled => Self::Cancelled,
            _ => Self::InvalidSource,
        }
    }
}
pub type Result<T> = std::result::Result<T, Failure>;
pub fn hex(digest: Digest) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(64);
    for b in digest {
        write!(s, "{b:02x}").unwrap();
    }
    s
}
/// Check the exact lowercase representation on every inventory row, even
/// when this request will never use the corresponding 32-byte digest.
pub fn validate_hash(text: &str) -> Result<()> {
    if text.len() != 64
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Failure::InvalidSource);
    }
    Ok(())
}
pub fn hash(text: &str) -> Result<Digest> {
    validate_hash(text)?;
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|_| Failure::InvalidSource)?;
    }
    Ok(out)
}
pub fn scope(registry: &str, project: &str) -> Digest {
    digest(format!("semantic-v1\0{registry}\0{project}").as_bytes())
}
#[derive(Clone, Debug)]
pub struct Entry {
    /// Original layer/relative_path, never opened as a local path by this crate.
    pub path: String,
    pub sha: Digest,
    pub size: usize,
}

/// Implementations supply only references from this exact project's pinned
/// snapshot. Authorization must be fresh even when every digest is cached.
pub trait Capture {
    fn authorize(&mut self) -> Result<()>;
    fn inventory(&mut self) -> Result<Vec<Entry>>;
    /// A hint for a single bounded source batch. An optimized transport may
    /// drop unrequested rows only after checking the full inventory, including
    /// peer duplicates and the file limit. The caller still authenticates all
    /// requested paths, digests and sizes before reading any source bytes.
    fn batch_inventory(
        &mut self,
        _paths: &std::collections::HashSet<String>,
    ) -> Result<Vec<Entry>> {
        self.inventory()
    }
    fn read(&mut self, entry: &Entry) -> Result<Vec<u8>>;
    /// Borrow an immutable reader-owned buffer for the duration of one
    /// operation. The callback cannot retain a reference to the bytes.
    /// Existing transports can keep returning an owned allocation.
    fn with_bytes<T: Send>(
        &mut self,
        entry: &Entry,
        inspect: impl FnOnce(&[u8]) -> Result<T> + Send,
    ) -> Result<T>
    where
        Self: Sized,
    {
        inspect(&self.read(entry)?)
    }
    /// Complete the retained read and all exit checks before publishing any
    /// derived facts. A paged client already closes every read separately.
    fn finish(&mut self) -> Result<()> {
        Ok(())
    }
    fn page_bytes(&self) -> usize {
        1024 * 1024
    }
    fn active(&self) -> bool {
        true
    }
}
pub struct Request<'a> {
    pub cache: &'a Path,
    pub scope: Digest,
    pub snapshot: Digest,
    pub query: Query<'a>,
    pub offset: usize,
}
#[derive(Default, Debug, Serialize, PartialEq, Eq)]
pub struct Counts {
    pub modules: usize,
    pub definitions: usize,
    pub sites: usize,
    pub resolved: usize,
    pub dynamic: usize,
    pub dispatch_kinds: BTreeMap<String, usize>,
    pub named: usize,
    pub candidates: usize,
    pub forms: usize,
    pub handlers: usize,
    pub linked: usize,
    pub truncated_forms: usize,
    pub unsupported: usize,
}
struct Form {
    owner: Key,
    module: Key,
    events: forms::Events,
}
type Inventory = BTreeMap<Key, Entry>;

pub(crate) fn check(source: &impl Capture) -> Result<()> {
    if source.active() {
        Ok(())
    } else {
        Err(Failure::Cancelled)
    }
}
fn verify_bytes(entry: &Entry, bytes: &[u8]) -> Result<()> {
    if entry.size != bytes.len() || digest(bytes) != entry.sha {
        return Err(Failure::InvalidSource);
    }
    Ok(())
}
fn with_verified<T: Send>(
    source: &mut impl Capture,
    entry: &Entry,
    inspect: impl FnOnce(&[u8]) -> Result<T> + Send,
) -> Result<T> {
    source.with_bytes(entry, |bytes| {
        verify_bytes(entry, bytes)?;
        inspect(bytes)
    })
}
// Parse inside the reader's borrow. Only owned facts outlive the verified bytes.
fn with_verified_text<T: Send>(
    source: &mut impl Capture,
    entry: &Entry,
    inspect: impl FnOnce(&str) -> Result<T> + Send,
) -> Result<T> {
    with_verified(source, entry, |bytes| {
        inspect(std::str::from_utf8(bytes).map_err(|_| Failure::InvalidSource)?)
    })
}

impl Request<'_> {
    /// Build a new view or reopen a compatible one. No access token, source
    /// text, stale binding or query result is restored from disk.
    pub fn run(&self, source: &mut impl Capture) -> Result<Reply> {
        check(source)?;
        source.authorize()?;
        let mut inventory = Inventory::new();
        for entry in source.inventory()? {
            if inventory.len() >= MAX_FILES {
                return Err(Failure::Limit);
            }
            let key = path_key(&entry.path)?;
            if inventory.insert(key, entry).is_some() {
                return Err(Failure::InvalidSource);
            }
        }
        check(source)?;
        let store = Store::acquire(self.cache, self.scope)?;
        let image = store.load()?;
        let records = store.parse(&image).unwrap_or_default();
        let mut changes = Changes::new();
        let mut forms = BTreeMap::new();
        let mut scanned = 0;
        let mut reused = 0;
        let mut bytes = 0usize;
        let mut remaining = LIMITS.facts;
        let mut counts = Counts::default();
        for (path, entry) in &inventory {
            check(source)?;
            let bsl = path.ends_with(".bsl");
            let form = path.ends_with("/ext/form.xml") || path.ends_with("/form.form");
            if !bsl && !form {
                counts.unsupported += usize::from(path.ends_with(".os"));
                continue;
            }
            bytes = bytes.checked_add(entry.size).ok_or(Failure::Limit)?;
            if entry.size > 16 * 1024 * 1024 || bytes > 1024 * 1024 * 1024 {
                return Err(Failure::Limit);
            }
            let cached = records
                .entries
                .get(&**path)
                .filter(|(sha, _)| *sha == entry.sha)
                .map(|(_, data)| *data);
            if bsl {
                if changes.len() >= LIMITS.modules {
                    return Err(Failure::Limit);
                }
                let mut m = if let Some(data) = cached {
                    reused += 1;
                    codec::Reader(data).module(path, entry.sha, remaining)?
                } else {
                    scanned += 1;
                    with_verified_text(source, entry, |text| {
                        module(path, entry.sha, text).map_err(Failure::from)
                    })?
                };
                // EDT has no Ext directory. Recheck the descriptor even for
                // cached modules, since it may have disappeared independently.
                if let [layer, "commonmodules", name, "module.bsl"] =
                    path.split('/').collect::<Vec<_>>().as_slice()
                {
                    let owner = format!("{layer}/commonmodules/{name}/{name}.mdo");
                    if inventory.contains_key(owner.as_str()) {
                        m.common = Some(Key::from(*name));
                    }
                }
                remaining = remaining.checked_sub(m.cost()).ok_or(Failure::Limit)?;
                changes.insert(path.clone(), Some(m));
            } else {
                let Some((owner, target)) = forms::paths(&entry.path) else {
                    counts.unsupported += 1;
                    continue;
                };
                let events: forms::Events = if let Some(data) = cached {
                    reused += 1;
                    serde_json::from_slice(data).map_err(|_| Failure::Corrupt)?
                } else {
                    scanned += 1;
                    with_verified_text(source, entry, |text| forms::parse(&entry.path, text))?
                };
                remaining = remaining
                    .checked_sub(events.names.len())
                    .ok_or(Failure::Limit)?;
                forms.insert(
                    path.clone(),
                    Form {
                        owner: path_key(&owner)?,
                        module: path_key(&target)?,
                        events,
                    },
                );
            }
        }
        let publish = records.snapshot != self.snapshot
            || scanned != 0
            || records.entries.len() != reused
            || image.is_empty();
        drop(records);
        drop(image);
        let mut index = Index::new(self.scope, LIMITS);
        let rev = index
            .apply(index.revision(), changes, || source.active())?
            .revision;
        let mut result = query::collect(self, &inventory, &index, &forms, counts, source)?;
        if matches!(self.query, Query::Unlinked) {
            unlinked::explain(&mut result, self.offset, source, &inventory, &forms)?;
        }
        check(source)?;
        source.finish()?;
        check(source)?;
        if publish {
            let mut out = store.start(self.snapshot);
            for (path, entry) in &inventory {
                check(source)?;
                if let Some((m, _)) = index.lookup(rev, path)? {
                    Store::record(&mut out, path, entry.sha, |out| {
                        codec::encode(m, out);
                        Ok(())
                    })?;
                } else if let Some(form) = forms.get(path) {
                    Store::record(&mut out, path, entry.sha, |out| {
                        serde_json::to_writer(out, &form.events).map_err(|_| Failure::Storage)
                    })?;
                }
            }
            store.commit(&out, &mut || {
                check(source)?;
                source.authorize()
            })?;
        }
        check(source)?;
        source.authorize()?;
        Ok(Reply {
            scanned,
            reused,
            ..result
        })
    }
}
