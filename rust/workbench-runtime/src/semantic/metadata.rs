//! Snapshot-bound metadata discovery. Only paths and digests from the
//! current inventory can select a record. A UUID is never an authorization
//! key or a reason to merge owners from different layers.
use super::{
    check,
    descriptors::{self, Descriptor, Name},
    hex,
    query::Page,
    Capture, Entry, Failure, Result, Store,
};
use crate::{digest, key, path_key};
use rentgen_workbench_index::Digest;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

pub const PROFILE: &str = "metadata-descriptors-v1";
pub struct Request<'a> {
    pub scope: Digest,
    pub snapshot: Digest,
    pub cache: &'a Path,
    /// In the catalog's declared order. Never taken from a client query.
    pub layers: &'a [(String, String)],
    pub layer: Option<&'a str>,
    pub kind: Option<&'a str>,
    pub name: &'a str,
    pub offset: usize,
}
#[derive(Default, Debug, Serialize)]
pub struct Layer {
    pub layer_id: String,
    pub declared: String,
    pub candidates: usize,
    pub invalid: usize,
    pub objects: usize,
    pub reason: Option<&'static str>,
    pub witness: Option<String>,
}
impl Layer {
    fn refuse(&mut self, why: &'static str, path: &str) {
        if self.reason.is_none() {
            self.reason = Some(why);
            self.witness = Some(path.to_string());
        }
    }
}
#[derive(Debug, Serialize)]
pub struct Reply {
    pub scope: String,
    pub snapshot: String,
    pub profile: &'static str,
    pub completeness: &'static str,
    pub layers: Vec<Layer>,
    pub scanned: usize,
    pub reused: usize,
    pub fields: usize,
    pub total_matches: usize,
    pub duplicate_uuid_owners: usize,
    pub rows: Vec<Value>,
    pub next_offset: Option<usize>,
}
struct Candidate {
    entry: Entry,
    index: usize,
    kind: &'static str,
    edt: bool,
}

struct Hit<'a> {
    reason: &'static str,
    field: Option<&'a Name>,
    other_synonym: Option<&'a str>,
}
fn matching<'a>(label: &'a Name, term: &str, field: bool) -> Option<Hit<'a>> {
    let matched_field = field.then_some(label);
    if key(&label.name).contains(term) {
        Some(Hit {
            reason: if field { "field" } else { "name" },
            field: matched_field,
            other_synonym: None,
        })
    } else {
        let (index, synonym) = label
            .synonyms
            .iter()
            .enumerate()
            .find(|(_, v)| key(v).contains(term))?;
        Some(Hit {
            reason: if field { "field_synonym" } else { "synonym" },
            field: matched_field,
            other_synonym: (index != 0).then_some(synonym),
        })
    }
}
fn hit<'a>(owner: &'a Descriptor, candidate: &Candidate, term: &str) -> Option<Hit<'a>> {
    let simple = |reason| {
        Some(Hit {
            reason,
            field: None,
            other_synonym: None,
        })
    };
    if term.is_empty() {
        return simple("inventory");
    }
    if let Some(found) = matching(&owner.owner, term, false) {
        return Some(found);
    }
    if key(candidate.kind).contains(term) {
        return simple("type");
    }
    if key(candidate.entry.path.split_once('/')?.1).contains(term) {
        return simple("path");
    }
    owner
        .fields
        .iter()
        .find_map(|field| matching(field, term, true))
}

fn text_filter(s: &str) -> bool {
    s.len() <= 1024 && s.chars().count() <= 256 && !s.chars().any(char::is_control)
}

pub fn storage_scope(scope: Digest) -> Digest {
    digest(&[PROFILE.as_bytes(), &[0], &scope].concat())
}

impl Request<'_> {
    fn inventory(&self, source: &mut impl Capture) -> Result<(Vec<Layer>, Vec<Candidate>)> {
        if self.layers.is_empty()
            || self.layers.len() > 64
            || !text_filter(self.name)
            || self
                .kind
                .is_some_and(|s| s.trim().is_empty() || !text_filter(s))
            || self.offset > 20_000
        {
            return Err(Failure::InvalidQuery);
        }
        let mut indices = HashMap::new();
        let mut layers = Vec::new();
        for (id, format) in self.layers {
            if id.is_empty()
                || id.len() > 64
                || !matches!(format.as_str(), "designer_xml" | "edt" | "unknown")
                || indices.insert(id.as_str(), layers.len()).is_some()
            {
                return Err(Failure::InvalidSource);
            }
            layers.push(Layer {
                layer_id: id.clone(),
                declared: format.clone(),
                ..Layer::default()
            });
        }
        if self.layer.is_some_and(|id| !indices.contains_key(id)) {
            return Err(Failure::InvalidQuery);
        }
        let mut unique = HashSet::new();
        let mut files = Vec::new();
        let mut total = 0usize;
        for entry in source.inventory()? {
            if unique.len() >= 20_000 {
                return Err(Failure::Limit);
            }
            if !unique.insert(path_key(&entry.path)?) {
                return Err(Failure::InvalidSource);
            }
            let (id, relative) = entry.path.split_once('/').ok_or(Failure::InvalidSource)?;
            let index = *indices.get(id).ok_or(Failure::InvalidSource)?;
            let layer = &mut layers[index];
            let declared_edt = layer.declared == "edt";
            if !declared_edt && relative.to_ascii_lowercase().ends_with(".mdo") {
                layer.refuse("edt_not_declared", &entry.path);
            }
            let Some((kind, edt)) = descriptors::candidate(relative) else {
                continue;
            };
            if declared_edt != edt {
                layer.refuse("format_mismatch", &entry.path);
            }
            total = total.checked_add(entry.size).ok_or(Failure::Limit)?;
            if total > 64 * 1024 * 1024 || entry.size > 4 * 1024 * 1024 {
                return Err(Failure::Limit);
            }
            layer.candidates += 1;
            files.push(Candidate {
                entry,
                index,
                kind,
                edt,
            });
        }
        for layer in &mut layers {
            if layer.candidates == 0 && layer.reason.is_none() {
                layer.reason = Some("no_descriptors");
            }
        }
        files.sort_unstable_by(|a, b| (a.index, &a.entry.path).cmp(&(b.index, &b.entry.path)));
        Ok((layers, files))
    }

    pub fn run(&self, source: &mut impl Capture) -> Result<Reply> {
        check(source)?;
        source.authorize()?;
        let (mut layers, files) = self.inventory(source)?;
        check(source)?;
        let cache = Store::acquire(self.cache, storage_scope(self.scope))?;
        let image = cache.load()?;
        let records = cache.parse(&image).unwrap_or_default();
        let mut scanned = 0;
        let mut reused = 0;
        let mut parsed = Vec::with_capacity(files.len());
        let mut uuids: HashMap<(usize, String), usize> = HashMap::new();
        for c in &files {
            check(source)?;
            let entry = &c.entry;
            let record: Option<Descriptor> = if let Some((_, data)) = records
                .entries
                .get(entry.path.as_str())
                .filter(|(sha, _)| *sha == entry.sha)
            {
                reused += 1;
                serde_json::from_slice(data).map_err(|_| Failure::Corrupt)?
            } else {
                let raw = source.read(entry)?;
                if raw.len() != entry.size || digest(&raw) != entry.sha {
                    return Err(Failure::InvalidSource);
                }
                scanned += 1;
                match descriptors::parse(&raw, c.kind, c.edt) {
                    Ok(meta) => Some(meta),
                    Err(Failure::InvalidSource) => None,
                    Err(e) => return Err(e),
                }
            };
            if let Some(meta) = &record {
                if let Some(uuid) = &meta.uuid {
                    *uuids
                        .entry((c.index, uuid.to_ascii_lowercase()))
                        .or_default() += 1;
                }
            } else {
                layers[c.index].invalid += 1;
                layers[c.index].refuse("invalid_descriptor", &entry.path);
            }
            parsed.push(record);
        }
        let publish = image.is_empty()
            || records.snapshot != self.snapshot
            || scanned > 0
            || records.entries.len() != reused;
        drop(records);
        drop(image);
        let term = key(self.name);
        let filter = self.kind.map(key);
        let mut page = Page::new(self.offset, source.page_bytes());
        let mut total_matches = 0;
        let mut duplicate_uuid_owners = 0;
        let mut fields = 0;
        for (c, record) in files.iter().zip(&parsed) {
            let layer = &mut layers[c.index];
            if layer.reason.is_some()
                || c.kind == "Configuration"
                || self.layer.is_some_and(|l| l != layer.layer_id)
            {
                continue;
            }
            check(source)?;
            let meta = record.as_ref().ok_or(Failure::Corrupt)?;
            layer.objects += 1;
            fields += meta.fields.len();
            let duplicate = meta
                .uuid
                .as_ref()
                .is_some_and(|id| uuids[&(c.index, id.to_ascii_lowercase())] > 1);
            duplicate_uuid_owners += usize::from(duplicate);
            if filter.as_ref().is_some_and(|kind| *kind != key(c.kind)) {
                continue;
            }
            if let Some(found) = hit(meta, c, &term) {
                total_matches += 1;
                page.push(||{
                    let mut row=json!({"kind":"metadata","path":c.entry.path,"sha256":hex(c.entry.sha),
                        "type":c.kind,"name":meta.owner.name,"synonym":meta.owner.synonyms.first(),
                        "match":found.reason,"observed_uuid":meta.uuid,"uuid_status":"unverified","duplicate_uuid":duplicate});
                    if let Some(value)=found.other_synonym {
                        row["matched_synonym"]=json!(value);
                    }
                    if let Some(field)=found.field{
                        row["matched_field"]=json!({"name":field.name,"synonym":field.synonyms.first()});
                    }
                    row
                })?;
            }
        }
        let (rows, next_offset) = page.finish(self.offset)?;
        layers.retain(|l| self.layer.is_none_or(|id| id == l.layer_id));
        let completeness = if layers.iter().all(|l| l.reason.is_none()) {
            "supported_layer_inventory"
        } else {
            "partial"
        };
        check(source)?;
        source.finish()?;
        check(source)?;
        if publish {
            let mut out = cache.start(self.snapshot);
            for (c, meta) in files.iter().zip(&parsed) {
                check(source)?;
                Store::record(&mut out, &c.entry.path, c.entry.sha, |out| {
                    serde_json::to_writer(out, meta).map_err(|_| Failure::Storage)
                })?;
            }
            cache.commit(&out, &mut || {
                check(source)?;
                source.authorize()
            })?;
        }
        check(source)?;
        source.authorize()?;
        Ok(Reply {
            scope: hex(self.scope),
            snapshot: hex(self.snapshot),
            profile: PROFILE,
            completeness,
            layers,
            scanned,
            reused,
            fields,
            total_matches,
            duplicate_uuid_owners,
            rows,
            next_offset,
        })
    }
}
