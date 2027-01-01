//! In-memory projection over Core-admitted source references. No file or network access.
use caseless::Caseless;
pub use rentgen_workbench_index::Error;
use rentgen_workbench_index::{Changes, Digest, Index, Key, Limits, Module, Revision, Update};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;
pub mod bsl_update;
pub mod buffers;
mod edt;
pub mod git_binding;
pub mod module_identity;
mod scan;
pub use scan::constructor::{
    attachment_hint, constructor_hint, AttachmentHint, ConstructorHint, TypeLiteral,
};

pub fn key(input: &str) -> Key {
    folded(input).into()
}

// An inventory uses each folded path once. Keep its allocation in the
// temporary set and reserve Arc conversion for keys shared by the index.
fn folded(input: &str) -> String {
    if input.is_ascii() {
        return input.to_ascii_lowercase();
    }
    // No combining marks, special folds or decomposed sequences in this
    // alphabet. Anything else goes through the complete NFC/casefold path.
    let mut lower = String::with_capacity(input.len());
    for ch in input.chars() {
        lower.push(match ch {
            'А'..='Я' => char::from_u32(ch as u32 + 32).unwrap(),
            'Ё' => 'ё',
            'а'..='я' | 'ё' => ch,
            c if c.is_ascii() => c.to_ascii_lowercase(),
            _ => return input.nfc().default_case_fold().collect(),
        });
    }
    lower
}
pub fn digest(raw: &[u8]) -> Digest {
    Sha256::digest(raw).into()
}
const MAX_PATH_BYTES: usize = 4353;

fn validate_path(path: &str) -> Result<(), Error> {
    if path.len() > MAX_PATH_BYTES
        || memchr::memchr3(b':', b'\\', 0, path.as_bytes()).is_some()
        || path.split('/').any(|s| matches!(s, "" | "." | ".."))
        || !path.contains('/')
    {
        return Err(Error::BadDelta);
    }
    Ok(())
}
/// Check a source reference and keep its original, byte-exact spelling.
/// A batch validates inventory paths without building a case-folded index.
pub fn source_path(layer: &str, relative: &str) -> Result<String, Error> {
    if layer.len() + 1 + relative.len() > MAX_PATH_BYTES || layer.contains('/') {
        return Err(Error::BadDelta);
    }
    let path = [layer, "/", relative].concat();
    validate_path(&path)?;
    Ok(path)
}

pub fn path_key(path: &str) -> Result<Key, Error> {
    Ok(folded_path(path)?.into())
}
fn folded_path(path: &str) -> Result<String, Error> {
    validate_path(path)?;
    Ok(folded(path))
}
pub struct Edit<'a> {
    pub path: &'a str,
    // None deletes the path. A digest alone may only reuse verified facts.
    pub content: Option<(Digest, Option<&'a str>)>,
}
pub struct Runtime {
    pub(crate) index: Index,
    limits: Limits,
}
pub struct Batch {
    pub scanned: usize,
    pub update: Update,
}
impl Runtime {
    pub fn new(scope: Digest, limits: Limits) -> Self {
        Self {
            index: Index::new(scope, limits),
            limits,
        }
    }
    pub fn index(&self) -> &Index {
        &self.index
    }
    pub fn apply<'a>(
        &mut self,
        rev: Revision,
        edits: impl IntoIterator<Item = Edit<'a>>,
        mut active: impl FnMut() -> bool,
    ) -> Result<Batch, Error> {
        if rev != self.index.revision() {
            return Err(Error::Stale);
        }
        let mut changes = Changes::new();
        let mut touched = BTreeSet::new();
        let mut scanned = 0;
        let mut facts = 0;
        for edit in edits {
            if !active() {
                return Err(Error::Cancelled);
            }
            let path = path_key(edit.path)?;
            if !path.ends_with(".bsl") || !touched.insert(path.clone()) {
                return Err(Error::BadDelta);
            }
            if touched.len() > self.limits.modules.saturating_mul(2) {
                return Err(Error::Capacity);
            }
            let Some((sha, source)) = edit.content else {
                changes.insert(path, None);
                continue;
            };
            if let Some(text) = source {
                if text.len() > 16 * 1024 * 1024 {
                    return Err(Error::Capacity);
                }
                if digest(text.as_bytes()) != sha {
                    return Err(Error::BadDelta);
                }
            }
            if self
                .index
                .lookup(rev, &path)?
                .is_some_and(|(m, _)| m.digest == sha)
            {
                continue;
            }
            let text = source.ok_or(Error::BadDelta)?;
            let m = module(&path, sha, text)?;
            facts += m.cost();
            if facts > self.limits.facts {
                return Err(Error::Capacity);
            }
            scanned += 1;
            changes.insert(path, Some(m));
        }
        Ok(Batch {
            scanned,
            update: self.index.apply(rev, changes, active)?,
        })
    }
}

fn module(path: &str, sha: Digest, text: &str) -> Result<Module, Error> {
    let mut m = empty_module(path, sha);
    scan::populate(&mut m, text)?;
    Ok(m)
}

fn empty_module(path: &str, sha: Digest) -> Module {
    let parts: Vec<_> = path.split('/').collect();
    let common = match parts.as_slice() {
        [.., "commonmodules", name, "ext", "module.bsl"] => Some(Key::from(*name)),
        _ => None,
    };
    Module {
        digest: sha,
        common,
        definitions: Default::default(),
        sites: vec![],
        dynamic: vec![],
    }
}

pub mod navigation;
pub mod operation;
pub mod persistence;
pub mod revision;
#[cfg(not(target_arch = "wasm32"))]
pub mod semantic;
#[cfg(target_arch = "wasm32")]
mod wasm;
