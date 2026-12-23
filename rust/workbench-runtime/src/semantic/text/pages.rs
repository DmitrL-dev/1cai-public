//! One bounded directory of match counts for the most recent paged query.
//! Arbitrary queries must never create an unbounded family of cache files.
use super::{check, counts_scope, Capture, Digest, Entry, Request, Result, Store, LIMITS};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;

type Inventory = BTreeMap<rentgen_workbench_index::Key, Option<Entry>>;

fn binding(query: &Request<'_>, files: &Inventory) -> Digest {
    let mut h = Sha256::new();
    h.update(b"literal-page-counts-v1\0");
    h.update(query.scope);
    h.update(query.snapshot);
    h.update((query.name.len() as u32).to_le_bytes());
    h.update(query.name.as_bytes());
    // Preserve the exact display spelling as well as the inventory order.
    for f in files.values().flatten() {
        h.update((f.path.len() as u64).to_le_bytes());
        h.update(f.path.as_bytes());
        h.update((f.size as u64).to_le_bytes());
        h.update(f.sha);
    }
    h.finalize().into()
}

pub(super) fn load(
    query: &Request<'_>,
    files: &Inventory,
    modules: usize,
) -> Result<Option<Vec<u32>>> {
    let store = Store::acquire(query.cache, counts_scope(query.scope))?;
    let image = store.load_bounded(256 + 4 * modules)?;
    let Ok(records) = store.parse(&image) else {
        return Ok(None);
    };
    let Some((tag, raw)) = records.entries.get("counts") else {
        return Ok(None);
    };
    if records.entries.len() != 1
        || records.snapshot != query.snapshot
        || raw.len() != 4 * modules
        || *tag != binding(query, files)
    {
        return Ok(None);
    }
    let mut total = 0;
    let mut counts = Vec::with_capacity(modules);
    for (f, &value) in files.values().flatten().zip(raw.as_chunks::<4>().0) {
        let n = u32::from_le_bytes(value);
        // Overlapping matches can begin at most once per byte offset.
        let max = (f.size + 1).saturating_sub(query.name.len());
        if n as usize > max || n as usize > LIMITS.facts - total {
            return Ok(None);
        }
        total += n as usize;
        counts.push(n);
    }
    Ok(Some(counts))
}

pub(super) fn save(
    query: &Request<'_>,
    files: &Inventory,
    counts: &[u32],
    source: &mut impl Capture,
) -> Result<()> {
    check(source)?;
    let store = Store::acquire(query.cache, counts_scope(query.scope))?;
    let mut out = store.start(query.snapshot);
    Store::record(&mut out, "counts", binding(query, files), |out| {
        out.reserve_exact(4 * counts.len());
        for count in counts {
            out.extend_from_slice(&count.to_le_bytes());
        }
        Ok(())
    })?;
    let current = store.load_bounded(out.len() + 32)?;
    if current.len() == out.len() + 32 && current.starts_with(&out) && store.parse(&current).is_ok()
    {
        return Ok(());
    }
    store.commit(&out, &mut || {
        check(source)?;
        source.authorize()
    })
}
