//! Join Designer events admitted by Core with the exact module in that snapshot.
//! This projection is never a substitute for a fresh Core source-read.
use crate::{digest, key, path_key, Edit, Runtime};
use rentgen_workbench_index::{Digest, Limits, Module};
use serde::Deserialize;

#[derive(Deserialize, PartialEq, Eq)]
struct Snapshot {
    project_id: String,
    snapshot_id: String,
    manifest_hash: String,
}
#[derive(Deserialize)]
struct Source {
    snapshot: Snapshot,
    layer_id: String,
    relative_path: String,
    raw_sha256: String,
}
#[derive(Deserialize)]
pub struct Request {
    owner: Source,
    form: Source,
    module: Source,
    events: Vec<String>,
    handler: String,
}
type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "INVALID_FORM_BINDING";
fn hash(raw: &str) -> Result<Digest> {
    if raw.len() != 64 || !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(INVALID);
    }
    let mut out = [0; 32];
    for (i, d) in out.iter_mut().enumerate() {
        *d = u8::from_str_radix(&raw[i * 2..i * 2 + 2], 16).map_err(|_| INVALID)?;
    }
    Ok(out)
}
pub fn linked(owner: &str, form: &str, module: &str) -> bool {
    let Some(stem) = owner.strip_suffix(".xml") else {
        return false;
    };
    let Some(form_dir) = form.strip_suffix("/Ext/Form.xml") else {
        return false;
    };
    if module.strip_suffix("/Ext/Form/Module.bsl") != Some(form_dir) {
        return false;
    }
    let Some((kind, name)) = stem.split_once('/') else {
        return false;
    };
    if kind.is_empty() || name.is_empty() || name.contains('/') {
        return false;
    }
    if kind == "CommonForms" {
        return form_dir == stem;
    }
    form_dir
        .strip_prefix(stem)
        .and_then(|s| s.strip_prefix("/Forms/"))
        .is_some_and(|name| !name.is_empty() && !name.contains('/'))
}
pub fn line(module: &Module, handler: &str) -> Result<u32> {
    match module.definitions.get(&key(handler)) {
        Some(Some(d)) => d.line.checked_sub(1).ok_or(INVALID),
        Some(None) => Err("AMBIGUOUS_FORM_HANDLER"),
        None => Err("FORM_HANDLER_NOT_FOUND"),
    }
}
impl Request {
    fn validate(&self) -> Result<(Digest, String, Digest)> {
        let m = &self.module;
        let snap = &m.snapshot;
        if snap.project_id.is_empty()
            || snap.snapshot_id != snap.manifest_hash
            || m.layer_id.contains('/')
            || self.events.len() > 200
            || !self.events.contains(&self.handler)
            || self.handler.is_empty()
            || self.handler.chars().count() > 256
            || !linked(
                &self.owner.relative_path,
                &self.form.relative_path,
                &m.relative_path,
            )
        {
            return Err(INVALID);
        }
        hash(&snap.snapshot_id)?;
        for reference in [&self.owner, &self.form, m] {
            if reference.snapshot != *snap || reference.layer_id != m.layer_id {
                return Err(INVALID);
            }
            hash(&reference.raw_sha256)?;
            path_key(&reference.relative_path).map_err(|_| INVALID)?;
        }
        let scope =
            digest(format!("workbench/1/{}/{}", snap.project_id, snap.manifest_hash).as_bytes());
        Ok((
            scope,
            format!("{}/{}", m.layer_id, m.relative_path),
            hash(&m.raw_sha256)?,
        ))
    }
}
#[derive(Default)]
pub struct Session {
    project: String,
    current: Option<Runtime>,
    previous: Option<Runtime>,
}
impl Session {
    // Each request follows a fresh authorized Core read. Carry over only raw
    // facts for that exact path + SHA. Never copy bindings across snapshots.
    pub fn locate(&mut self, req: &Request, source: Option<&str>) -> Result<(u32, bool)> {
        let (scope, path, sha) = req.validate()?;
        let id = path_key(&path).map_err(|_| INVALID)?;
        let limits = Limits {
            modules: 64,
            facts: 200_000,
        };
        if self.project != req.module.snapshot.project_id {
            self.project = req.module.snapshot.project_id.clone();
            self.current = None;
            self.previous = None;
        }
        if self
            .current
            .as_ref()
            .is_some_and(|r| r.index.revision().scope != scope)
        {
            self.previous = self.current.take();
        }
        let rt = self
            .current
            .get_or_insert_with(|| Runtime::new(scope, limits));
        if let Some((module, _)) = rt
            .index
            .lookup(rt.index.revision(), &id)
            .map_err(|_| INVALID)?
        {
            if module.digest != sha {
                return Err("SOURCE_REF_MISMATCH");
            }
            return Ok((line(module, &req.handler)?, false));
        }
        let prior = self
            .previous
            .as_ref()
            .and_then(|r| r.index.lookup(r.index.revision(), &id).ok().flatten())
            .map(|(module, _)| module)
            .filter(|m| m.digest == sha);
        if rt.index.revision().generation >= limits.modules as u64 {
            *rt = Runtime::new(scope, limits);
        }
        let revision = if let Some(module) = prior {
            let delta = [(id.clone(), Some(module.clone()))].into_iter().collect();
            rt.index
                .apply(rt.index.revision(), delta, || true)
                .map_err(|_| "MODULE_INDEX_LIMIT")?
                .revision
        } else {
            let text = source.ok_or("NEED_SOURCE")?;
            if text.len() > 1048576 {
                return Err("DOCUMENT_SIZE_LIMIT");
            }
            let edit = Edit {
                path: &path,
                content: Some((sha, Some(text))),
            };
            rt.apply(rt.index.revision(), [edit], || true)
                .map_err(|e| match e {
                    crate::Error::Capacity => "MODULE_INDEX_LIMIT",
                    _ => "CONTENT_HASH_MISMATCH",
                })?
                .update
                .revision
        };
        let (module, _) = rt
            .index
            .lookup(revision, &id)
            .map_err(|_| INVALID)?
            .ok_or(INVALID)?;
        Ok((line(module, &req.handler)?, prior.is_none()))
    }
}
