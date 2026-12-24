//! Bounded source frames. A plain batch never opens a lexical cache.
use super::{check, hash, hex, scope, Capture, Failure, Result};
use crate::{digest, path_key};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    project_id: String,
    snapshot_id: String,
    manifest_hash: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Ref {
    snapshot: Snapshot,
    layer_id: String,
    relative_path: String,
    raw_sha256: String,
}

/// The CLI frame is built once, in Rust. The SDK receives only the page
/// because it owns the independent text and structured representations.
#[derive(Clone, Copy)]
pub enum BatchOutput<'a> {
    Cli(&'a str),
    Mcp,
    Page,
}

#[derive(Serialize)]
struct Row<'a> {
    r#ref: &'a Ref,
    raw_sha256: &'a str,
    size_bytes: usize,
    encoding: &'static str,
    data: String,
}

impl<'a> Row<'a> {
    fn new(reference: &'a Ref, bytes: &[u8]) -> Self {
        Self {
            r#ref: reference,
            raw_sha256: &reference.raw_sha256,
            size_bytes: bytes.len(),
            encoding: "base64",
            data: STANDARD.encode(bytes),
        }
    }
}

impl BatchOutput<'_> {
    pub(super) fn limit(self) -> usize {
        match self {
            Self::Mcp => 640 * 1024,
            Self::Cli(_) | Self::Page => 1024 * 1024,
        }
    }

    fn finish(self, mut frame: Vec<u8>) -> Result<Vec<u8>> {
        if let Self::Cli(id) = self {
            if id.len() != 36 {
                return Err(Failure::InvalidQuery);
            }
            frame.extend_from_slice(br#"},"request_id":"#);
            serde_json::to_writer(&mut frame, id).map_err(|_| Failure::Limit)?;
            frame.extend_from_slice(b"}\n");
        }
        if frame.len() > 2 * 1024 * 1024 {
            return Err(Failure::Limit);
        }
        Ok(frame)
    }

    pub(super) fn module(self, page: &super::identity::Reply, bytes: String) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct Module<'a> {
            #[serde(flatten)]
            page: &'a super::identity::Reply,
            source: Row<'a>,
        }
        let binding = &page.identity;
        let (layer, path) = binding.path.split_once('/').ok_or(Failure::InvalidSource)?;
        let reference = Ref {
            snapshot: Snapshot {
                project_id: binding.project_id.clone(),
                snapshot_id: binding.snapshot.clone(),
                manifest_hash: binding.snapshot.clone(),
            },
            layer_id: layer.into(),
            relative_path: path.into(),
            raw_sha256: binding.sha256.clone(),
        };
        let source = Row::new(&reference, bytes.as_bytes());
        drop(bytes);
        let mut frame = Vec::with_capacity(source.data.len() + 2048);
        if matches!(self, Self::Cli(_)) {
            frame.extend_from_slice(br#"{"result":{"module_source":"#);
        }
        serde_json::to_writer(&mut frame, &Module { page, source }).map_err(|_| Failure::Limit)?;
        self.finish(frame)
    }
}

fn decode(refs: &str) -> Result<Vec<Ref>> {
    if refs.len() > 65536 {
        return Err(Failure::Limit);
    }
    let requested: Vec<Ref> = serde_json::from_str(refs).map_err(|_| Failure::InvalidQuery)?;
    if requested.is_empty() || requested.len() > 32 {
        return Err(Failure::InvalidQuery);
    }
    Ok(requested)
}

/// A storage hint only. Neither the inventory nor authorization can come
/// from this list. The reader still validates the original request below.
pub fn batch_paths(refs: &str) -> Result<Vec<(String, String)>> {
    Ok(decode(refs)?
        .into_iter()
        .map(|r| (r.layer_id, r.relative_path))
        .collect())
}

pub fn read_batch(
    source: &mut impl Capture,
    registry: &str,
    project: &str,
    snapshot: &str,
    refs: &str,
    output: BatchOutput<'_>,
) -> Result<Vec<u8>> {
    let requested = decode(refs)?;
    hash(snapshot)?;
    let mut unique = HashSet::new();
    let mut wanted = Vec::with_capacity(requested.len());
    for r in &requested {
        if r.snapshot.project_id != project
            || r.snapshot.snapshot_id != snapshot
            || r.snapshot.manifest_hash != snapshot
        {
            return Err(Failure::RefMismatch);
        }
        let path = format!("{}/{}", r.layer_id, r.relative_path);
        if r.layer_id.contains('/') || path_key(&path).is_err() || !unique.insert(path.clone()) {
            return Err(Failure::InvalidQuery);
        }
        wanted.push((path, hash(&r.raw_sha256).map_err(|_| Failure::RefMismatch)?));
    }
    check(source)?;
    source.authorize()?;
    let mut inventory = HashMap::new();
    for entry in source.inventory()? {
        if inventory.len() >= super::MAX_FILES {
            return Err(Failure::Limit);
        }
        if inventory.insert(entry.path.clone(), entry).is_some() {
            return Err(Failure::InvalidSource);
        }
    }
    // Preflight every reference and the total before materializing any bytes.
    let mut total = 0usize;
    let mut entries = Vec::with_capacity(wanted.len());
    for (path, sha) in wanted {
        let entry = inventory.remove(&path).ok_or(Failure::SourceNotFound)?;
        if entry.sha != sha {
            return Err(Failure::RefMismatch);
        }
        total = total.checked_add(entry.size).ok_or(Failure::Limit)?;
        if total > output.limit() {
            return Err(Failure::Limit);
        }
        entries.push(entry);
    }
    drop(inventory);
    // Keep exactly one response buffer and one row in progress. Moving a
    // complete page through a JSON tree more than doubles peak allocations.
    let mut frame =
        Vec::with_capacity(total.div_ceil(3) * 4 + refs.len() + entries.len() * 192 + 512);
    if matches!(output, BatchOutput::Cli(_)) {
        frame.extend_from_slice(br#"{"result":{"source_batch":"#);
    }
    // Both interpolated strings are validated, lowercase hexadecimal.
    write!(
        &mut frame,
        r#"{{"scope":"{}","snapshot":"{}","total_bytes":{},"sources":["#,
        hex(scope(registry, project)),
        snapshot,
        total
    )?;
    for (i, (entry, reference)) in entries.iter().zip(requested).enumerate() {
        check(source)?;
        let bytes = source.read(entry)?;
        if bytes.len() != entry.size || digest(&bytes) != entry.sha {
            return Err(Failure::InvalidSource);
        }
        if i != 0 {
            frame.push(b',');
        }
        let row = Row::new(&reference, &bytes);
        drop(bytes);
        serde_json::to_writer(&mut frame, &row).map_err(|_| Failure::Limit)?;
    }
    frame.extend_from_slice(b"]}");
    let frame = output.finish(frame)?;
    check(source)?;
    source.finish()?;
    check(source)?;
    source.authorize()?;
    Ok(frame)
}
