//! Join Designer and EDT form events with the exact module in a Core snapshot.
//! This projection is never a substitute for a fresh Core source-read.
use crate::{digest, key, path_key, scan};
use rentgen_workbench_index::{Digest, Key, Module};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::Arc};

pub mod attachment;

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
    #[serde(default)]
    events: Vec<String>,
    #[serde(default)]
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
    if let Some(dir) = form.strip_suffix("/Form.form") {
        let Some((stem, file)) = owner.rsplit_once('/') else {
            return false;
        };
        let Some((kind, name)) = stem.split_once('/') else {
            return false;
        };
        return !kind.is_empty()
            && !name.is_empty()
            && !name.contains('/')
            && file.strip_suffix(".mdo") == Some(name)
            && module.strip_suffix("/Module.bsl") == Some(dir)
            && dir
                .strip_prefix(stem)
                .and_then(|s| s.strip_prefix("/Forms/"))
                .is_some_and(|s| !s.is_empty() && !s.contains('/'));
    }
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

/// Offline differential check. Compare every local name, row and duplicate
/// against a full scan. The editor does not expose export flags or call sites.
pub fn agrees_with_graph(graph: &Module, text: &str) -> Result<bool> {
    let mut local = Module {
        digest: graph.digest,
        common: None,
        definitions: BTreeMap::new(),
        sites: vec![],
        dynamic: vec![],
    };
    scan::declarations(&mut local, text).map_err(|_| "MODULE_INDEX_LIMIT")?;
    let rows = |(k, d): (&Key, &Option<rentgen_workbench_index::Declaration>)| {
        (k.clone(), d.as_ref().map(|d| d.line))
    };
    Ok(local
        .definitions
        .iter()
        .map(rows)
        .eq(graph.definitions.iter().map(rows)))
}
impl Request {
    /// Only after a verified form read. The open command later validates the
    /// module and its selected handler again against these same references.
    pub fn edt_handlers(&self, text: &str) -> Result<crate::edt::Handlers> {
        self.validate_sources()?;
        if !self.form.relative_path.ends_with("/Form.form")
            || !self.events.is_empty()
            || !self.handler.is_empty()
        {
            return Err(INVALID);
        }
        if text.len() > 1048576 {
            return Err("DOCUMENT_SIZE_LIMIT");
        }
        if digest(text.as_bytes()) != hash(&self.form.raw_sha256)? {
            return Err("CONTENT_HASH_MISMATCH");
        }
        crate::edt::handlers(text)
    }

    fn validate(&self) -> Result<(Key, Digest)> {
        if self.events.len() > 200
            || !self.events.contains(&self.handler)
            || self.handler.is_empty()
            || self.handler.chars().count() > 256
        {
            return Err(INVALID);
        }
        self.validate_sources()
    }
    fn validate_sources(&self) -> Result<(Key, Digest)> {
        let m = &self.module;
        let snap = &m.snapshot;
        if snap.project_id.is_empty()
            || snap.snapshot_id != snap.manifest_hash
            || m.layer_id.is_empty()
            || m.layer_id.contains('/')
            || !linked(
                &self.owner.relative_path,
                &self.form.relative_path,
                &m.relative_path,
            )
        {
            return Err(INVALID);
        }
        hash(&snap.snapshot_id)?;
        hash(&self.owner.raw_sha256)?;
        hash(&self.form.raw_sha256)?;
        for reference in [&self.owner, &self.form, m] {
            if reference.snapshot != *snap || reference.layer_id != m.layer_id {
                return Err(INVALID);
            }
            crate::validate_path(&reference.relative_path).map_err(|_| INVALID)?;
        }
        let path = path_key(&format!("{}/{}", m.layer_id, m.relative_path)).map_err(|_| INVALID)?;
        Ok((path, hash(&m.raw_sha256)?))
    }
}

const MAX_MODULES: usize = 64;
const MAX_DEFINITIONS: usize = 200_000;

#[derive(Default)]
struct Table {
    snapshot: String,
    entries: BTreeMap<Key, Arc<Module>>,
    definitions: usize,
}

#[derive(Default)]
pub struct Session {
    project: String,
    current: Table,
    previous: Table,
}

impl Session {
    pub fn locate(&mut self, req: &Request, source: Option<&str>) -> Result<(u32, bool)> {
        self.resolve(req, source.map(|text| (text, None)))
    }

    // Only the synchronous, trusted transport can provide the digest of the
    // actual buffer. It never comes from a workspace or a JSON request.
    pub(crate) fn resolve(
        &mut self,
        req: &Request,
        source: Option<(&str, Option<Digest>)>,
    ) -> Result<(u32, bool)> {
        let (id, sha) = req.validate()?;
        let snap = &req.module.snapshot;
        let same_project = self.project == snap.project_id;
        let same_snapshot = same_project && self.current.snapshot == snap.snapshot_id;
        if same_snapshot {
            if let Some(m) = self.current.entries.get(&id) {
                if m.digest != sha {
                    return Err("SOURCE_REF_MISMATCH");
                }
                return Ok((line(m, &req.handler)?, false));
            }
        }
        // Reuse declarations only. A fresh request must link the owner, form,
        // layer, event and module again, even for identical source bytes.
        let prior = if same_snapshot {
            &self.previous
        } else {
            &self.current
        };
        let cached = prior
            .entries
            .get(&id)
            .filter(|m| same_project && m.digest == sha);
        let scanned = cached.is_none();
        let module = if let Some(m) = cached {
            Arc::clone(m)
        } else {
            let (text, actual) = source.ok_or("NEED_SOURCE")?;
            if text.len() > 1048576 {
                return Err("DOCUMENT_SIZE_LIMIT");
            }
            if actual.unwrap_or_else(|| digest(text.as_bytes())) != sha {
                return Err("CONTENT_HASH_MISMATCH");
            }
            let mut m = Module {
                digest: sha,
                common: None,
                definitions: BTreeMap::new(),
                sites: vec![],
                dynamic: vec![],
            };
            scan::declarations(&mut m, text).map_err(|_| "MODULE_INDEX_LIMIT")?;
            Arc::new(m)
        };
        let size = module.definitions.len();
        if size > MAX_DEFINITIONS {
            return Err("MODULE_INDEX_LIMIT");
        }
        // A miss or a malformed response must not evict a valid snapshot.
        if !same_snapshot {
            self.previous = if same_project {
                std::mem::take(&mut self.current)
            } else {
                Table::default()
            };
            self.project.clone_from(&snap.project_id);
            self.current = Table {
                snapshot: snap.snapshot_id.clone(),
                ..Table::default()
            };
        }
        let table = &mut self.current;
        if table.entries.len() == MAX_MODULES || table.definitions + size > MAX_DEFINITIONS {
            table.entries.clear();
            table.definitions = 0;
        }
        table.definitions += size;
        let row = line(&module, &req.handler);
        table.entries.insert(id, module);
        Ok((row?, scanned))
    }
}
