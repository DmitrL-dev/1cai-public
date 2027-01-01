//! Bounded source frames. A plain batch never opens a lexical cache.
use super::{check, hash, hex, scope, with_verified, Capture, Entry, Failure, Result};
use crate::path_key;
use base64::{display::Base64Display, engine::general_purpose::STANDARD, Engine};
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
    #[serde(serialize_with = "write_base64")]
    data: &'a [u8],
}

// Module replies use the formatter directly. A batch plans empty strings first.
fn write_base64<S: serde::Serializer>(data: &[u8], out: S) -> std::result::Result<S::Ok, S::Error> {
    out.collect_str(&Base64Display::new(data, &STANDARD))
}

impl<'a> Row<'a> {
    fn new(reference: &'a Ref, bytes: &'a [u8]) -> Self {
        Self {
            r#ref: reference,
            raw_sha256: &reference.raw_sha256,
            size_bytes: bytes.len(),
            encoding: "base64",
            data: bytes,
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
        let mut frame = Vec::with_capacity(bytes.len().div_ceil(3) * 4 + 2048);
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
    let plan = output.prepare(source, registry, project, snapshot, refs)?;
    let mut frame = vec![0; plan.frame_len()];
    let (_, result) = plan.write_into(&mut frame);
    result.map(|()| frame)
}

struct Slot {
    entry: Entry,
    offset: usize,
    encoded: usize,
}

/// One preflight borrows the selected capture until the last authorization.
/// Offsets address the small JSON envelope with empty data strings.
pub struct PreparedBatch<'a, C> {
    source: &'a mut C,
    envelope: Vec<u8>,
    slots: Vec<Slot>,
    len: usize,
}

impl BatchOutput<'_> {
    pub fn prepare<'a, C: Capture>(
        self,
        source: &'a mut C,
        registry: &str,
        project: &str,
        snapshot: &str,
        refs: &str,
    ) -> Result<PreparedBatch<'a, C>> {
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
            if r.layer_id.contains('/') || path_key(&path).is_err() || !unique.insert(path.clone())
            {
                return Err(Failure::InvalidQuery);
            }
            wanted.push((path, hash(&r.raw_sha256).map_err(|_| Failure::RefMismatch)?));
        }
        check(source)?;
        source.authorize()?;
        let files = source.batch_inventory(&unique)?;
        if files.len() > super::MAX_FILES {
            return Err(Failure::Limit);
        }
        let mut inventory = HashMap::with_capacity(files.len());
        for Entry { path, sha, size } in files {
            if inventory.insert(path, (sha, size)).is_some() {
                return Err(Failure::InvalidSource);
            }
        }
        // Preflight every reference and the total before materializing any bytes.
        let mut total = 0usize;
        let mut entries = Vec::with_capacity(wanted.len());
        for (path, sha) in wanted {
            let (actual, size) = inventory.remove(&path).ok_or(Failure::SourceNotFound)?;
            if actual != sha {
                return Err(Failure::RefMismatch);
            }
            total = total.checked_add(size).ok_or(Failure::Limit)?;
            if total > self.limit() {
                return Err(Failure::Limit);
            }
            entries.push(Entry { path, sha, size });
        }
        drop(inventory);
        let mut frame = Vec::with_capacity(refs.len() + entries.len() * 192 + 512);
        if matches!(self, BatchOutput::Cli(_)) {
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
        let mut slots = Vec::with_capacity(entries.len());
        let mut payload = 0usize;
        for (entry, reference) in entries.into_iter().zip(requested) {
            if !slots.is_empty() {
                frame.push(b',');
            }
            let row = Row {
                size_bytes: entry.size,
                ..Row::new(&reference, &[])
            };
            serde_json::to_writer(&mut frame, &row).map_err(|_| Failure::Limit)?;
            // Never guess an insertion point if the row schema changes.
            if !frame.ends_with(br#","data":""}"#) {
                return Err(Failure::InvalidSource);
            }
            let encoded = base64::encoded_len(entry.size, true).ok_or(Failure::Limit)?;
            payload = payload.checked_add(encoded).ok_or(Failure::Limit)?;
            slots.push(Slot {
                entry,
                offset: frame.len() - 2, // just before the closing quote and brace
                encoded,
            });
        }
        frame.extend_from_slice(b"]}");
        let envelope = self.finish(frame)?;
        let len = envelope.len().checked_add(payload).ok_or(Failure::Limit)?;
        if len > 2 * 1024 * 1024 {
            return Err(Failure::Limit);
        }
        Ok(PreparedBatch {
            source,
            envelope,
            slots,
            len,
        })
    }
}

struct Pending<'a>(&'a mut [u8]);

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

impl<'a, C: Capture> PreparedBatch<'a, C> {
    pub fn frame_len(&self) -> usize {
        self.len
    }

    /// Consume the plan. No writer callback can observe a partial response.
    /// Return the transport so its original error can be propagated by the caller.
    pub fn write_into(mut self, dst: &mut [u8]) -> (&'a mut C, Result<()>) {
        if dst.len() != self.len {
            return (self.source, Err(Failure::Limit));
        }
        let mut pending = Pending(dst);
        let result = self.fill(pending.0);
        if result.is_ok() {
            // Disarm the wipe only after the final access check.
            pending.0 = &mut [];
        }
        (self.source, result)
    }

    fn fill(&mut self, mut dst: &mut [u8]) -> Result<()> {
        let mut start = 0;
        for slot in &self.slots {
            check(self.source)?;
            dst.write_all(&self.envelope[start..slot.offset])?;
            let (data, tail) = dst
                .split_at_mut_checked(slot.encoded)
                .ok_or(Failure::Limit)?;
            // Standard Base64 contains no JSON escapes. Encode each item
            // independently, including its own padding, into the final buffer.
            with_verified(self.source, &slot.entry, |bytes| {
                let n = STANDARD
                    .encode_slice(bytes, data)
                    .map_err(|_| Failure::Limit)?;
                if n != slot.encoded {
                    return Err(Failure::Limit);
                }
                Ok(())
            })?;
            dst = tail;
            start = slot.offset;
        }
        dst.write_all(&self.envelope[start..])?;
        if !dst.is_empty() {
            return Err(Failure::Limit);
        }
        check(self.source)?;
        self.source.finish()?;
        check(self.source)?;
        self.source.authorize()
    }
}
