//! Read-only owner evidence for one exact BSL module. The UUID directory
//! accelerates duplicate detection. Selected declarations are always reparsed
//! from the retained bytes, even when their directory entries are current.
use super::{
    check, descriptors::identity::Document, hex, read, BatchOutput, Capture, Entry, Failure,
    Result, Store,
};
use crate::{
    digest,
    edt::identifier,
    module_identity::{folder_kind, target, Binding, Object, Target},
    path_key,
};
use rentgen_workbench_index::Digest;
use serde::Serialize;
use std::{collections::HashSet, path::Path};

pub const PROFILE: &str = "module-identity-v1";
const MAX_IDS: usize = 20_000;
const MAX_DESCRIPTORS: usize = 4096;
const XML_LIMIT: usize = 4 * 1024 * 1024;
const TOTAL_LIMIT: usize = 64 * 1024 * 1024;

pub struct Request<'a> {
    pub project: &'a str,
    pub scope: Digest,
    pub snapshot: Digest,
    pub cache: &'a Path,
    pub layers: &'a [(String, String)],
    pub path: &'a str,
}
#[derive(Debug, Serialize)]
pub struct Reply {
    pub profile: &'static str,
    pub scope: String,
    pub snapshot: String,
    pub coverage: &'static str,
    pub materialization_allowed: bool,
    pub scanned: usize,
    pub reused: usize,
    pub identities: usize,
    pub module_input_id: String,
    pub identity: Binding,
}

struct Descriptor {
    entry: Entry,
    kind: &'static str,
    name: String,
}
impl Descriptor {
    fn object(&self, id: &str) -> Object {
        Object {
            kind: self.kind.into(),
            name: self.name.clone(),
            uuid: id.into(),
            path: self.entry.path.clone(),
            sha256: hex(self.entry.sha),
        }
    }
    fn parse(&self, source: &mut impl Capture, mdo: bool) -> Result<Document> {
        let bytes = source.read(&self.entry)?;
        if bytes.len() != self.entry.size || digest(&bytes) != self.entry.sha {
            return Err(Failure::InvalidSource);
        }
        Document::parse(&bytes, self.kind, &self.name, mdo)
    }
}

struct Inventory<'a> {
    layer: &'a str,
    format: &'a str,
    encoding: &'static str,
    module: Entry,
    files: Vec<Descriptor>,
    selected: Target<'a>,
}

// The strict reader has already validated and canonicalized every UUID.
// The directory contains fixed-width values so sorting and duplicate checks
// need neither strings nor a second JSON tree.
fn pack(ids: &[String]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(16 * ids.len());
    for id in ids {
        let first = out.len();
        for group in id.split('-') {
            for pair in group.as_bytes().as_chunks::<2>().0 {
                let pair = std::str::from_utf8(pair).map_err(|_| Failure::InvalidSource)?;
                out.push(u8::from_str_radix(pair, 16).map_err(|_| Failure::InvalidSource)?);
            }
        }
        if out.len() - first != 16 {
            return Err(Failure::InvalidSource);
        }
    }
    Ok(out)
}

// Keep the set of identity declarations separate from searchable metadata.
// In particular, including an extra folder here must not change older search
// result counts or their cache profile.
fn candidate(relative: &str) -> Result<Option<(&'static str, &str, bool)>> {
    let mdo = relative.ends_with(".mdo");
    if !mdo && !relative.ends_with(".xml") {
        let folded = relative.to_ascii_lowercase();
        if folded.ends_with(".xml") || folded.ends_with(".mdo") {
            return Err(Failure::InvalidSource);
        }
        return Ok(None);
    }
    if relative == "Configuration.xml" || relative == "Configuration/Configuration.mdo" {
        return Ok(Some(("Configuration", "Configuration", mdo)));
    }
    if !mdo && (!relative.contains('/') || relative.split('/').any(|p| p == "Ext")) {
        return Ok(None);
    }
    let stem = relative
        .strip_suffix(if mdo { ".mdo" } else { ".xml" })
        .ok_or(Failure::InvalidSource)?;
    let parts: Vec<_> = stem.split('/').collect();
    let Some((&name, containers)) = parts.split_last() else {
        return Err(Failure::InvalidSource);
    };
    if !identifier(name) || containers.iter().any(|s| !identifier(s)) {
        return Err(Failure::InvalidSource);
    }
    let kind = match (mdo, containers) {
        (true, [folder, dir]) if *dir == name => folder_kind(folder),
        (false, ["CommonPictures"]) => Some("CommonPicture"),
        (false, ["Languages"]) => Some("Language"),
        (false, ["StyleItems"]) => Some("StyleItem"),
        (false, [folder]) => folder_kind(folder),
        (false, [folder, _, leaf]) if folder_kind(folder).is_some() => match *leaf {
            "Forms" => Some("Form"),
            "Commands" => Some("Command"),
            "Templates" => Some("Template"),
            "Subsystems" if *folder == "Subsystems" => Some("Subsystem"),
            _ => None,
        },
        (false, [.., "Subsystems"])
            if containers.len() % 2 == 1
                && containers.iter().step_by(2).all(|v| *v == "Subsystems") =>
        {
            Some("Subsystem")
        }
        _ => None,
    }
    .ok_or(Failure::InvalidSource)?;
    Ok(Some((kind, name, mdo)))
}

impl<'a> Request<'a> {
    fn inventory(&self, source: &mut impl Capture) -> Result<Inventory<'_>> {
        if self.path.len() > 4353 || self.layers.is_empty() || self.layers.len() > 64 {
            return Err(Failure::InvalidQuery);
        }
        let (layer, _) = self.path.split_once('/').ok_or(Failure::InvalidQuery)?;
        let mut known = HashSet::new();
        for (name, _) in self.layers {
            if name.is_empty()
                || name.len() > 64
                || name.contains('/')
                || !known.insert(name.as_str())
            {
                return Err(Failure::InvalidSource);
            }
        }
        let (_, format) = self
            .layers
            .iter()
            .find(|(id, _)| id == layer)
            .ok_or(Failure::SourceNotFound)?;
        if !matches!(format.as_str(), "designer_xml" | "edt") {
            return Err(Failure::InvalidSource);
        }
        let mut files = Vec::new();
        let mut unique = HashSet::new();
        let mut module = None;
        let mut profile = None;
        let mut total = 0usize;
        for entry in source.inventory()? {
            check(source)?;
            if unique.len() >= 20_000 {
                return Err(Failure::Limit);
            }
            if !unique.insert(path_key(&entry.path)?) {
                return Err(Failure::InvalidSource);
            }
            let (id, relative) = entry.path.split_once('/').ok_or(Failure::InvalidSource)?;
            if !known.contains(id) {
                return Err(Failure::InvalidSource);
            }
            if id != layer {
                continue;
            }
            if entry.path == self.path {
                if entry.size > 16 * 1024 * 1024 {
                    return Err(Failure::Limit);
                }
                module = Some(entry);
                continue;
            }
            let Some((kind, name, mdo)) = candidate(relative)? else {
                continue;
            };
            if (mdo && format != "edt") || *profile.get_or_insert(mdo) != mdo {
                return Err(Failure::InvalidSource);
            }
            total = total.checked_add(entry.size).ok_or(Failure::Limit)?;
            if entry.size > XML_LIMIT
                || total > TOTAL_LIMIT
                || files.len() >= MAX_DESCRIPTORS
                || (format == "edt" && files.len() >= 2048)
            {
                return Err(Failure::Limit);
            }
            files.push(Descriptor {
                kind,
                name: name.into(),
                entry,
            });
        }
        files.sort_unstable_by(|a, b| a.entry.path.cmp(&b.entry.path));
        let module = module.ok_or(Failure::SourceNotFound)?;
        let encoding = if profile.ok_or(Failure::InvalidSource)? {
            "mdo"
        } else {
            "xml"
        };
        let selected = target(self.path, format, encoding).ok_or(Failure::InvalidQuery)?;
        let missing = |path: &str| {
            files
                .binary_search_by(|f| f.entry.path.as_str().cmp(path))
                .is_err()
        };
        if missing(&selected.root)
            || selected
                .form
                .as_ref()
                .is_some_and(|(_, path)| missing(path))
        {
            return Err(Failure::InvalidSource);
        }
        Ok(Inventory {
            layer,
            format,
            encoding,
            module,
            files,
            selected,
        })
    }

    pub fn run(&self, source: &mut impl Capture) -> Result<Reply> {
        self.execute(source, true, None).map(|(page, _)| page)
    }

    /// Only this explicit read returns the module. Ordinary identity queries
    /// drop it before opening the directory, even when the index is cold.
    pub fn module_source(
        &self,
        source: &mut impl Capture,
        output: BatchOutput<'_>,
    ) -> Result<Vec<u8>> {
        let (reply, bytes) = self.execute(source, true, Some(output.limit()))?;
        let frame = output.module(&reply, bytes.ok_or(Failure::InvalidSource)?)?;
        check(source)?;
        source.authorize()?;
        Ok(frame)
    }

    /// Full independent rebuild for comparing the directory and read costs.
    pub fn full_scan(&self, source: &mut impl Capture) -> Result<Reply> {
        self.execute(source, false, None).map(|(page, _)| page)
    }

    fn execute(
        &self,
        source: &mut impl Capture,
        indexed: bool,
        limit: Option<usize>,
    ) -> Result<(Reply, Option<String>)> {
        check(source)?;
        source.authorize()?;
        let inv = self.inventory(source)?;
        let selected = &inv.selected;
        // Read the actual module, not just its name or its catalogue digest.
        if limit.is_some_and(|max| inv.module.size > max) {
            return Err(Failure::Limit);
        }
        let verified = read(source, &inv.module)?;
        let module = limit.is_some().then_some(verified);
        let key = digest(
            &[
                PROFILE.as_bytes(),
                b"\0uuid16\0",
                &self.scope,
                b"\0",
                inv.layer.as_bytes(),
                b"\0",
                inv.format.as_bytes(),
                b"\0",
                inv.encoding.as_bytes(),
            ]
            .concat(),
        );
        let store = indexed
            .then(|| Store::acquire(self.cache, key))
            .transpose()?;
        let bytes = store
            .as_ref()
            .map(|s| s.load_bounded(24 * 1024 * 1024))
            .transpose()?
            .unwrap_or_default();
        let records = store
            .as_ref()
            .and_then(|s| s.parse(&bytes).ok())
            .unwrap_or_default();
        let mut ids = HashSet::new();
        let mut root = None;
        let mut leaf = None;
        let mut reused = 0;
        let cached_ids = |file: &Descriptor| {
            records
                .entries
                .get(file.entry.path.as_str())
                .filter(|(sha, raw)| {
                    sha == &file.entry.sha
                        && !raw.is_empty()
                        && raw.len() <= MAX_IDS * 16
                        && raw.len().is_multiple_of(16)
                })
                .map(|(_, raw)| *raw)
        };
        let update = records.snapshot != self.snapshot
            || records.entries.len() != inv.files.len()
            || inv.files.iter().any(|file| cached_ids(file).is_none());
        let mut output = store
            .as_ref()
            .filter(|_| update)
            .map(|s| s.start(self.snapshot));
        for file in &inv.files {
            check(source)?;
            let path = &file.entry.path;
            let is_root = *path == selected.root;
            let is_form = selected.form.as_ref().is_some_and(|(_, p)| p == path);
            let cached = cached_ids(file);
            let data;
            let raw = if let Some(raw) = cached.filter(|_| !is_root && !is_form) {
                reused += 1;
                raw
            } else {
                let doc = file.parse(source, inv.encoding == "mdo")?;
                data = pack(&doc.ids)?;
                if !update && cached != Some(&data) {
                    return Err(Failure::Corrupt);
                }
                if is_root {
                    let subject = file.object(&doc.ids[0]);
                    if let Some((name, _)) = &selected.form {
                        match (inv.encoding, doc.forms.get(*name)) {
                            ("mdo", Some(Some(id))) => {
                                leaf = Some(Object {
                                    kind: "Form".into(),
                                    name: name.to_string(),
                                    ..file.object(id)
                                });
                            }
                            ("xml", Some(None)) => {}
                            _ => return Err(Failure::InvalidSource),
                        }
                    }
                    root = Some(subject);
                } else if is_form {
                    leaf = Some(file.object(&doc.ids[0]));
                }
                &data
            };
            for chunk in raw.as_chunks::<16>().0 {
                if ids.len() >= MAX_IDS {
                    return Err(Failure::Limit);
                }
                if *chunk == [0; 16] || !ids.insert(*chunk) {
                    return Err(Failure::InvalidSource);
                }
            }
            if let Some(out) = output.as_mut() {
                Store::record(out, path, file.entry.sha, |out| {
                    out.extend_from_slice(raw);
                    Ok(())
                })?;
            }
        }
        let root = root.ok_or(Failure::InvalidSource)?;
        let (object, owner) = match selected.form {
            Some(_) => (leaf.ok_or(Failure::InvalidSource)?, Some(root)),
            None => (root, None),
        };
        let identity = Binding {
            project_id: self.project.to_owned(),
            snapshot: hex(self.snapshot),
            path: self.path.into(),
            sha256: hex(inv.module.sha),
            source_format: inv.format.to_owned(),
            encoding: inv.encoding.into(),
            object,
            owner,
        };
        if !identity.valid() {
            return Err(Failure::InvalidSource);
        }
        check(source)?;
        source.finish()?;
        if let (Some(s), Some(out)) = (store, output) {
            s.commit(&out, &mut || {
                check(source)?;
                source.authorize()
            })?;
        }
        check(source)?;
        source.authorize()?;
        let reply = Reply {
            profile: PROFILE,
            scope: hex(self.scope),
            snapshot: hex(self.snapshot),
            coverage: "partial",
            materialization_allowed: false,
            scanned: inv.files.len() - reused,
            reused,
            identities: ids.len(),
            module_input_id: crate::revision::snapshot_input_id(&identity)
                .map_err(|_| Failure::InvalidSource)?,
            identity,
        };
        Ok((reply, module))
    }
}
