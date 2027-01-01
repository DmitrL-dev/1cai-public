//! Private per-session inventory for the POSIX reader. Paths are exact,
//! including case and Unicode representation. Manifest membership, first
//! metadata and the visit marker share one key for the lifetime of the read.
use pyo3::prelude::*;
use std::collections::BTreeMap;

// Exact order of _posix_source_tree._stamp. No hashing or time rounding.
// dev, ino, mode, uid, gid, nlink, size, mtime_ns, ctime_ns, flags.
// A Darwin device can be signed. Timestamps may predate the epoch or exceed
// i64 when expressed as nanoseconds.
type Stamp = (i128, u64, u32, u32, u32, u64, i64, i128, i128, u64);

#[derive(Default)]
struct Entry {
    first: Option<Stamp>,
    // None for directories and for observations made before manifest
    // validation. Each completed walk leaves all files with the same bit.
    visited: Option<bool>,
}

#[derive(Default)]
#[pyclass(module = "_rentgen_semantic")]
pub(crate) struct Inventory {
    entries: BTreeMap<Box<str>, Entry>,
    observations: usize,
    files: usize,
    sealed: bool,
    walking: bool,
    bit: bool,
    remaining: usize,
    failed: bool,
}

impl Inventory {
    fn matches(entry: &mut Entry, stamp: Stamp, count: &mut usize) -> bool {
        match &entry.first {
            Some(original) => *original == stamp,
            None => {
                entry.first = Some(stamp);
                *count += 1;
                true
            }
        }
    }
}

#[pymethods]
impl Inventory {
    // Lexical helpers only. Never resolve names against the filesystem, strip
    // components or normalize case/Unicode. Other spellings stay with pathlib.
    #[staticmethod]
    fn path_depth(path: &str) -> Option<usize> {
        path.split('/').try_fold(0, |depth, part| {
            (!matches!(part, "" | "." | "..") && !part.contains('\0')).then_some(depth + 1)
        })
    }

    #[staticmethod]
    fn split_leaf(path: &str) -> Option<(&str, &str)> {
        Self::path_depth(path)?;
        Some(path.rsplit_once('/').unwrap_or(("", path)))
    }

    // Compatibility with the standalone stamp API. Copies, directory
    // checks and the first manifest read do not count as walk visits.
    fn observe(&mut self, path: &str, stamp: Stamp) -> bool {
        let entry = match self.entries.get_mut(path) {
            Some(row) => row,
            None => self.entries.entry(path.into()).or_default(),
        };
        Self::matches(entry, stamp, &mut self.observations)
    }

    // The host supplies the paths from an already authenticated manifest.
    // Preserve the first stamp when promoting the manifest itself to a file.
    fn expect_file(&mut self, path: &str) -> bool {
        if self.sealed || path.is_empty() {
            return false;
        }
        let entry = self.entries.entry(path.into()).or_default();
        if entry.visited.is_none() {
            entry.visited = Some(false);
            self.files += 1;
        }
        true
    }

    fn file_count(&self) -> usize {
        self.files
    }

    fn begin_files(&mut self) -> bool {
        if self.walking || self.files == 0 || self.failed {
            return false;
        }
        self.sealed = true;
        self.walking = true;
        self.bit = !self.bit;
        self.remaining = self.files;
        true
    }

    // None delegates to the host's exact permitted-directory check. A
    // known file with a changed stamp or duplicate visit poisons this walk.
    fn visit_file(&mut self, path: &str, stamp: Stamp) -> Option<bool> {
        if !self.walking || self.failed {
            return Some(false);
        }
        let entry = self.entries.get_mut(path)?;
        let previous = entry.visited?;
        if previous == self.bit
            || self.remaining == 0
            || !Self::matches(entry, stamp, &mut self.observations)
        {
            self.failed = true;
            return Some(false);
        }
        entry.visited = Some(self.bit);
        self.remaining -= 1;
        Some(true)
    }

    fn finish_files(&mut self) -> bool {
        if !self.walking || self.remaining != 0 || self.failed {
            self.failed = true;
            return false;
        }
        self.walking = false;
        true
    }

    fn __len__(&self) -> usize {
        self.observations
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}
