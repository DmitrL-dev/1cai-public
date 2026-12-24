//! Read-only owner evidence for one exact BSL module. The UUID directory
//! accelerates duplicate detection. Selected declarations are always reparsed
//! from the retained bytes, even when their directory entries are current.
use super::{
    check, descriptors::identity::Document, hex, with_verified, BatchOutput, Capture, Entry,
    Failure, Result, Store,
};
use crate::{
    digest,
    edt::identifier,
    folded_path,
    module_identity::{folder_kind, target, Binding, Object, Target},
};
use rentgen_workbench_index::Digest;
use serde::Serialize;
use sha2::{Digest as _, Sha256};
use std::{collections::HashSet, path::Path};

mod affected;
mod layers;
mod relocation;
pub const PROFILE: &str = "module-identity-v1";
const MAX_IDS: usize = 20_000;
const MAX_DESCRIPTORS: usize = 4096;
const XML_LIMIT: usize = 4 * 1024 * 1024;
const TOTAL_LIMIT: usize = 64 * 1024 * 1024;

/// Read the declared UUID from one exact common template descriptor.
/// This is local evidence only. It does not establish UUID uniqueness
/// across the configuration or identify the contents of an archive.
pub fn common_template_uuid(
    source: &mut impl Capture,
    entry: &Entry,
    format: &str,
    name: &str,
) -> Result<String> {
    check(source)?;
    source.authorize()?;
    let (_, relative) = entry.path.split_once('/').ok_or(Failure::RefMismatch)?;
    let Some(("CommonTemplate", declared, mdo)) = candidate(relative)? else {
        return Err(Failure::RefMismatch);
    };
    if declared != name || !matches!((format, mdo), ("designer_xml", false) | ("edt", true)) {
        return Err(Failure::RefMismatch);
    }
    if entry.size > XML_LIMIT {
        return Err(Failure::Limit);
    }
    let uuid = with_verified(source, entry, |raw| {
        let doc = Document::parse(raw, "CommonTemplate", name, mdo)?;
        if doc.ids.len() != 1 || !doc.forms.is_empty() {
            return Err(Failure::InvalidSource);
        }
        doc.ids.into_iter().next().ok_or(Failure::InvalidSource)
    })?;
    check(source)?;
    source.authorize()?;
    Ok(uuid)
}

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
    pub source_set: crate::revision::SourceSet,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verification: Option<crate::revision::Verification>,
    pub identity: Binding,
}

#[derive(Clone, Copy, PartialEq)]
enum ReadPlan {
    Indexed(Option<usize>),
    Independent,
    VerifyInputs(Option<usize>),
}

struct Descriptor {
    entry: Entry,
    kind: &'static str,
    name: std::ops::Range<usize>,
}
impl Descriptor {
    fn object(&self, id: &str) -> Object {
        Object {
            kind: self.kind.into(),
            name: self.entry.path[self.name.clone()].into(),
            uuid: id.into(),
            path: self.entry.path.clone(),
            sha256: hex(self.entry.sha),
        }
    }
    fn parse(&self, source: &mut impl Capture, mdo: bool) -> Result<Document> {
        with_verified(source, &self.entry, |bytes| {
            Document::parse(bytes, self.kind, &self.entry.path[self.name.clone()], mdo)
        })
    }
}

struct Inventory<'a> {
    layer: &'a str,
    format: &'a str,
    encoding: &'static str,
    module: Entry,
    other_sha256: Digest,
    other_bytes: u64,
    count: usize,
    files: Vec<Descriptor>,
    peers: Vec<Entry>,
    selected: Target<'a>,
}

// Lengths are bytes. Raw names stay private to the current read. The
// manifest layer order matters, the iteration order of the reader does not.
fn field(hash: &mut Sha256, value: &str) -> Result<()> {
    let size = u32::try_from(value.len()).map_err(|_| Failure::Limit)?;
    hash.update(size.to_le_bytes());
    hash.update(value.as_bytes());
    Ok(())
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
        let suffix = &relative.as_bytes()[relative.len().saturating_sub(4)..];
        if suffix.eq_ignore_ascii_case(b".xml") || suffix.eq_ignore_ascii_case(b".mdo") {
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
    let Some((containers, name)) = stem.rsplit_once('/') else {
        return Err(Failure::InvalidSource);
    };
    if !identifier(name) {
        return Err(Failure::InvalidSource);
    }
    // All accepted literal directory names are identifiers. Only user names
    // require a character walk. Do not allocate a Vec for each cached path.
    let kind = match (mdo, containers.split_once('/')) {
        (true, Some((folder, dir))) if dir == name => folder_kind(folder),
        (false, None) => match containers {
            "CommonPictures" => Some("CommonPicture"),
            "Languages" => Some("Language"),
            "StyleItems" => Some("StyleItem"),
            folder => folder_kind(folder),
        },
        (false, Some((folder, rest))) if folder_kind(folder).is_some() => {
            let (owner, leaf) = rest.split_once('/').ok_or(Failure::InvalidSource)?;
            if !identifier(owner) {
                return Err(Failure::InvalidSource);
            }
            match leaf {
                "Forms" => Some("Form"),
                "Commands" => Some("Command"),
                "Templates" => Some("Template"),
                _ if folder == "Subsystems" && nested_subsystems(leaf) => Some("Subsystem"),
                _ => None,
            }
        }
        _ => None,
    }
    .ok_or(Failure::InvalidSource)?;
    Ok(Some((kind, name, mdo)))
}

fn nested_subsystems(path: &str) -> bool {
    let mut parts = path.split('/');
    while parts.next() == Some("Subsystems") {
        match parts.next() {
            None => return true,
            Some(owner) if identifier(owner) => (),
            _ => return false,
        }
    }
    false
}

/// Merge the sorted UUID directory and selected layer by exact path. A
/// missing or changed record is a cache miss. A malformed stream invalidates
/// the entire directory, including its already matched prefix.
fn directory<'a>(
    store: &Store,
    bytes: &'a [u8],
    snapshot: Digest,
    files: &[Descriptor],
) -> Result<(Vec<Option<&'a [u8]>>, bool)> {
    let mut slots = vec![None; files.len()];
    let mut next = 0;
    let mut previous = None;
    let mut seen = 0;
    let pin = store.visit(bytes, |path, sha, raw| {
        if previous.is_some_and(|prior| prior >= path) || seen >= MAX_DESCRIPTORS {
            return Err(Failure::Corrupt);
        }
        previous = Some(path);
        seen += 1;
        while next < files.len() && files[next].entry.path.as_str() < path {
            next += 1;
        }
        if let Some(file) = files.get(next) {
            if file.entry.path == path
                && file.entry.sha == sha
                && !raw.is_empty()
                && raw.len() <= MAX_IDS * 16
                && raw.len().is_multiple_of(16)
            {
                slots[next] = Some(raw);
                next += 1;
            }
        }
        Ok(())
    })?;
    let update = pin != snapshot || seen != files.len() || slots.iter().any(Option::is_none);
    Ok((slots, update))
}

impl<'a> Request<'a> {
    fn inventory<T>(
        &self,
        source: &mut impl Capture,
        plan: ReadPlan,
        project: impl FnOnce(&[Entry]) -> Result<T>,
    ) -> Result<(Inventory<'_>, T)> {
        check(source)?;
        source.authorize()?;
        if self.path.len() > 4353 || self.layers.is_empty() || self.layers.len() > 64 {
            return Err(Failure::InvalidQuery);
        }
        let (layer, _) = self.path.split_once('/').ok_or(Failure::InvalidQuery)?;
        let mut known = HashSet::new();
        let mut other = Sha256::new();
        other.update(b"rentgen.retained-sources-v1\0");
        other.update((self.layers.len() as u32).to_le_bytes());
        for (name, format) in self.layers {
            if name.is_empty()
                || name.len() > 64
                || name.contains('/')
                || !known.insert(name.as_str())
            {
                return Err(Failure::InvalidSource);
            }
            field(&mut other, name)?;
            field(&mut other, format)?;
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
        let mut module = None;
        let mut profile = None;
        let mut total = 0usize;
        let mut entries = source.inventory()?;
        let count = entries.len();
        if count > 20_000 {
            return Err(Failure::Limit);
        }
        let mut unique = HashSet::with_capacity(count);
        entries.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        let projection = project(&entries)?;
        let mut other_bytes = 0_u64;
        let mut peers = Vec::new();
        for entry in entries {
            check(source)?;
            if !unique.insert(folded_path(&entry.path)?.into_boxed_str()) {
                return Err(Failure::InvalidSource);
            }
            let (id, relative) = entry.path.split_once('/').ok_or(Failure::InvalidSource)?;
            if !known.contains(id) {
                return Err(Failure::InvalidSource);
            }
            if entry.path == self.path {
                if entry.size > 16 * 1024 * 1024 {
                    return Err(Failure::Limit);
                }
                module = Some(entry);
                continue;
            }
            let size = u64::try_from(entry.size).map_err(|_| Failure::Limit)?;
            if size > 64 * 1024 * 1024 {
                return Err(Failure::Limit);
            }
            other_bytes += size;
            field(&mut other, &entry.path)?;
            other.update(size.to_le_bytes());
            other.update(entry.sha);
            let descriptor = if id == layer {
                candidate(relative)?
            } else {
                None
            };
            let Some((kind, name, mdo)) = descriptor else {
                if matches!(plan, ReadPlan::VerifyInputs(_)) {
                    peers.push(entry);
                }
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
            // Both validated suffixes have four ASCII bytes. Keep one copy
            // of the path until an actual descriptor has to be read.
            let end = entry.path.len() - 4;
            files.push(Descriptor {
                kind,
                name: end - name.len()..end,
                entry,
            });
        }
        // Descriptors retain the order of the sorted inventory.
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
        Ok((
            Inventory {
                layer,
                format,
                encoding,
                module,
                other_sha256: other.finalize().into(),
                other_bytes,
                count,
                files,
                peers,
                selected,
            },
            projection,
        ))
    }

    pub fn run(&self, source: &mut impl Capture) -> Result<Reply> {
        self.execute(source, ReadPlan::Indexed(None))
            .map(|(page, _)| page)
    }

    /// Only explicit module reads return source bytes. Ordinary identity
    /// queries drop them before opening the directory.
    pub fn module_source(
        &self,
        source: &mut impl Capture,
        output: BatchOutput<'_>,
    ) -> Result<Vec<u8>> {
        self.frame(source, output, ReadPlan::Indexed(Some(output.limit())))
    }

    /// Produce the same bounded frame while verifying every retained file
    /// in the same reader that supplied the selected module.
    pub fn verified_module_source(
        &self,
        source: &mut impl Capture,
        output: BatchOutput<'_>,
    ) -> Result<Vec<u8>> {
        self.frame(source, output, ReadPlan::VerifyInputs(Some(output.limit())))
    }

    fn frame(
        &self,
        source: &mut impl Capture,
        output: BatchOutput<'_>,
        plan: ReadPlan,
    ) -> Result<Vec<u8>> {
        let (reply, bytes) = self.execute(source, plan)?;
        let frame = output.module(&reply, bytes.ok_or(Failure::InvalidSource)?)?;
        check(source)?;
        source.authorize()?;
        Ok(frame)
    }

    /// Full independent rebuild for comparing the directory and read costs.
    pub fn full_scan(&self, source: &mut impl Capture) -> Result<Reply> {
        self.execute(source, ReadPlan::Independent)
            .map(|(page, _)| page)
    }

    /// Validate all retained bytes in one reader. Bypass the directory
    /// entirely, even when it happens to match the selected snapshot.
    pub fn verify_inputs(&self, source: &mut impl Capture) -> Result<Reply> {
        self.verify_and_project(source, |_| Ok(()))
            .map(|(page, _)| page)
    }

    /// Derive a private projection of the sorted catalogue. The caller
    /// receives it only after checking every byte and closing the session.
    pub(crate) fn verify_and_project<T>(
        &self,
        source: &mut impl Capture,
        project: impl FnOnce(&[Entry]) -> Result<T>,
    ) -> Result<(Reply, T)> {
        let plan = ReadPlan::VerifyInputs(None);
        let (inv, projection) = self.inventory(source, plan, project)?;
        let (reply, _) = self.read_inventory(source, plan, inv)?;
        Ok((reply, projection))
    }

    fn execute(
        &self,
        source: &mut impl Capture,
        plan: ReadPlan,
    ) -> Result<(Reply, Option<String>)> {
        let (inv, ()) = self.inventory(source, plan, |_| Ok(()))?;
        self.read_inventory(source, plan, inv)
    }

    fn read_inventory(
        &self,
        source: &mut impl Capture,
        plan: ReadPlan,
        inv: Inventory<'_>,
    ) -> Result<(Reply, Option<String>)> {
        let selected = &inv.selected;
        // Read the actual module, not just its name or its catalogue digest.
        let limit = match plan {
            ReadPlan::Indexed(limit) | ReadPlan::VerifyInputs(limit) => limit,
            ReadPlan::Independent => None,
        };
        if limit.is_some_and(|max| inv.module.size > max) {
            return Err(Failure::Limit);
        }
        let module = with_verified(source, &inv.module, |bytes| {
            let text = std::str::from_utf8(bytes).map_err(|_| Failure::InvalidSource)?;
            Ok(limit.map(|_| text.to_owned()))
        })?;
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
        let store = matches!(plan, ReadPlan::Indexed(_))
            .then(|| Store::acquire(self.cache, key))
            .transpose()?;
        let bytes = store
            .as_ref()
            .map(|s| s.load_bounded(24 * 1024 * 1024))
            .transpose()?
            .unwrap_or_default();
        let (slots, update) = store
            .as_ref()
            .and_then(|s| directory(s, &bytes, self.snapshot, &inv.files).ok())
            .unwrap_or_else(|| (Vec::new(), true));
        let mut ids = HashSet::with_capacity(inv.files.len() * 2);
        let mut root = None;
        let mut leaf = None;
        let mut reused = 0;
        let mut output = store
            .as_ref()
            .filter(|_| update)
            .map(|s| s.start(self.snapshot));
        for (index, file) in inv.files.iter().enumerate() {
            check(source)?;
            let path = &file.entry.path;
            let is_root = *path == selected.root;
            let is_form = selected.form.as_ref().is_some_and(|(_, p)| p == path);
            let cached = slots.get(index).copied().flatten();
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
        // Only VerifyInputs retains these entries. They may be binary and
        // need no text decoding. Release each buffer before the next read.
        for entry in inv.peers {
            check(source)?;
            with_verified(source, &entry, |_| Ok(()))?;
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
        let module_input_id =
            crate::revision::snapshot_input_id(&identity).map_err(|_| Failure::InvalidSource)?;
        let source_set = crate::revision::SourceSet::create(
            module_input_id.clone(),
            self.layers.len(),
            inv.count,
            inv.other_bytes,
            hex(inv.other_sha256),
        )
        .map_err(|_| Failure::InvalidSource)?;
        let verification = matches!(plan, ReadPlan::VerifyInputs(_))
            .then(|| source_set.verification(inv.module.size))
            .transpose()
            .map_err(|_| Failure::InvalidSource)?;
        let reply = Reply {
            profile: PROFILE,
            scope: hex(self.scope),
            snapshot: hex(self.snapshot),
            coverage: "partial",
            materialization_allowed: false,
            scanned: inv.files.len() - reused,
            reused,
            identities: ids.len(),
            module_input_id,
            source_set,
            verification,
            identity,
        };
        Ok((reply, module))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognize_only_eligible_descriptors_including_nested_subsystems() {
        for (path, kind, name, edt) in [
            ("Configuration.xml", "Configuration", "Configuration", false),
            (
                "Configuration/Configuration.mdo",
                "Configuration",
                "Configuration",
                true,
            ),
            ("Catalogs/Заказ.xml", "Catalog", "Заказ", false),
            ("Catalogs/Заказ/Forms/Поиск.xml", "Form", "Поиск", false),
            ("Catalogs/Заказ/Заказ.mdo", "Catalog", "Заказ", true),
            (
                "CommonPictures/Иконка.xml",
                "CommonPicture",
                "Иконка",
                false,
            ),
            (
                "Subsystems/A/Subsystems/Б/Subsystems/С.xml",
                "Subsystem",
                "С",
                false,
            ),
            (
                "Subsystems/A/Subsystems/Б/Subsystems/С/Subsystems/末.xml",
                "Subsystem",
                "末",
                false,
            ),
        ] {
            assert_eq!(candidate(path).unwrap(), Some((kind, name, edt)));
        }
        for path in [
            "Other.xml",
            "Catalogs/Заказ/Ext/Form.xml",
            "Ext/A.xml",
            "Subsystems/Ext/A.xml",
            "Ext/Form.form",
            "Module.bsl",
        ] {
            assert_eq!(candidate(path).unwrap(), None);
        }
        for path in [
            "Catalogs/A/B.mdo",
            "Unknown/A.xml",
            "Catalogs/1.xml",
            "Catalogs/Заказ/Blank/Поиск.xml",
            "Catalogs/A/Subsystems/B/Subsystems/C.xml",
            "Subsystems/A/Subsystems/Б/Forms/С.xml",
            "Subsystems/A/Subsystems/Б/Subsystems/1.xml",
            "Subsystems/A/С.xml",
            "Catalogs/Пример.XmL",
        ] {
            assert!(candidate(path).is_err(), "{path}");
        }
    }
}
