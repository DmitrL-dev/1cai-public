//! One owner per POSIX snapshot read. Keep the first file observations
//! inline and compare every field on subsequent walks, including at close.
use pyo3::prelude::*;
use std::collections::BTreeMap;

// Exact order of _posix_source_tree._stamp. No hashing or time rounding.
// dev, ino, mode, uid, gid, nlink, size, mtime_ns, ctime_ns, flags.
// A Darwin device can be signed. Timestamps may predate the epoch or exceed
// i64 when expressed as nanoseconds.
type Stamp = (i128, u64, u32, u32, u32, u64, i64, i128, i128, u64);

#[derive(Default)]
#[pyclass(module = "_rentgen_semantic")]
pub(crate) struct Inventory {
    first: BTreeMap<Box<str>, Stamp>,
}

#[pymethods]
impl Inventory {
    // Names are the exact retained paths. Case folding is only for search.
    fn observe(&mut self, path: &str, stamp: Stamp) -> bool {
        match self.first.get(path) {
            Some(original) => *original == stamp,
            None => {
                self.first.insert(path.into(), stamp);
                true
            }
        }
    }

    fn __len__(&self) -> usize {
        self.first.len()
    }

    fn clear(&mut self) {
        self.first.clear();
    }
}
