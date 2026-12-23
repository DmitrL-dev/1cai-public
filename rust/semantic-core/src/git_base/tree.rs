//! Match only catalog paths. Never check out a commit, run a conversion
//! filter, or ask Git to interpret a source path from the selected project.
use rentgen_workbench_runtime::path_key;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub(super) const MISMATCH: &str = "GIT_TREE_MISMATCH";
const PROBE: &str = "GIT_TREE_PROBE_FAILED";
type Result<T> = std::result::Result<T, &'static str>;
pub(super) type Roots = BTreeMap<String, String>;

pub(super) fn oid(value: &[u8], width: usize) -> bool {
    value.len() == width
        && matches!(width, 40 | 64)
        && value
            .iter()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}

fn blob_id(raw: &[u8], width: usize) -> Result<String> {
    let header = format!("blob {}\0", raw.len());
    Ok(match width {
        40 => format!(
            "{:x}",
            Sha1::new()
                .chain_update(header)
                .chain_update(raw)
                .finalize()
        ),
        64 => format!(
            "{:x}",
            Sha256::new()
                .chain_update(header)
                .chain_update(raw)
                .finalize()
        ),
        _ => return Err(PROBE),
    })
}

pub(super) fn matches_blob(raw: &[u8], expected: &[u8]) -> bool {
    blob_id(raw, expected.len()).is_ok_and(|id| expected == id.as_bytes())
}

/// Commit to the complete, already validated NUL-delimited listing with
/// just one OID replaced. No second tree image is needed in memory.
pub(super) fn substituted(
    listing: &[u8],
    offset: usize,
    width: usize,
    raw: &[u8],
) -> Result<[u8; 32]> {
    let end = offset.checked_add(width).ok_or(PROBE)?;
    if !listing.get(offset..end).is_some_and(|v| oid(v, width)) {
        return Err(PROBE);
    }
    Ok(Sha256::new()
        .chain_update(&listing[..offset])
        .chain_update(blob_id(raw, width)?)
        .chain_update(&listing[end..])
        .finalize()
        .into())
}

/// Resolve an offset returned by Inventory::bind only on the multi-file path.
/// Leave the memory cost of the two earlier protocols unchanged.
pub(super) fn matched_path(listing: &[u8], offset: usize, width: usize) -> Result<(&str, bool)> {
    let start = offset.checked_sub(b"100644 blob ".len()).ok_or(PROBE)?;
    let executable = match listing.get(start..offset).ok_or(PROBE)? {
        b"100644 blob " => false,
        b"100755 blob " => true,
        _ => return Err(PROBE),
    };
    let end = offset.checked_add(width).ok_or(PROBE)?;
    let bytes = listing
        .get(end..)
        .and_then(|line| line.strip_prefix(b"\t"))
        .ok_or(PROBE)?;
    let n = bytes
        .iter()
        .position(|ch| *ch == 0)
        .filter(|n| *n > 0)
        .ok_or(PROBE)?;
    Ok((
        std::str::from_utf8(&bytes[..n]).map_err(|_| MISMATCH)?,
        executable,
    ))
}

fn key(path: &str) -> Result<Arc<str>> {
    path_key(&format!("root/{path}")).map_err(|_| MISMATCH)
}

pub(super) struct Inventory<'a, T> {
    roots: &'a Roots,
    expected: HashMap<Arc<str>, (String, Option<T>)>,
    pub metadata: usize,
}

pub(super) struct Matched<T> {
    /// Absolute byte offsets of the checked, fixed-width object IDs.
    pub blobs: Vec<(T, usize)>,
    pub outside: usize,
    pub other_roots: usize,
    pub metadata: usize,
}

impl<'a, T> Inventory<'a, T> {
    pub fn new(roots: &'a Roots) -> Result<Self> {
        if roots.is_empty() || roots.len() > 256 {
            return Err(MISMATCH);
        }
        let mut prefixes = Vec::<String>::new();
        for root in roots.values() {
            let prefix = if root == "." {
                String::new()
            } else {
                let folded = key(root)?;
                // Only the repository's own .git metadata may be omitted.
                // A layer rooted inside it could turn an omitted path into
                // an apparently ordinary CommonModules or Forms path.
                if folded.as_ref() == "root/.git" || folded.starts_with("root/.git/") {
                    return Err(MISMATCH);
                }
                format!("{folded}/")
            };
            if prefixes
                .iter()
                .any(|b| b.starts_with(&prefix) || prefix.starts_with(b))
            {
                return Err(MISMATCH);
            }
            prefixes.push(prefix);
        }
        Ok(Self {
            roots,
            expected: HashMap::new(),
            metadata: 0,
        })
    }

    pub fn add(&mut self, layer: &str, relative: &str, reference: T) -> Result<()> {
        let root = self.roots.get(layer).ok_or(MISMATCH)?;
        let path = if root == "." {
            relative.to_owned()
        } else {
            format!("{root}/{relative}")
        };
        if path == ".git" || path.starts_with(".git/") {
            self.metadata += 1;
            return Ok(());
        }
        let folded = key(&path)?;
        if folded.as_ref() == "root/.git"
            || folded.starts_with("root/.git/")
            || self
                .expected
                .insert(folded, (path, Some(reference)))
                .is_some()
        {
            return Err(MISMATCH);
        }
        Ok(())
    }

    // Walk the NUL-delimited listing in place. Keep only matched object IDs
    // and references, never the raw blobs or a second copy of the full tree.
    pub fn bind(self, listing: &[u8], width: usize) -> Result<Matched<T>> {
        let mut out = Matched {
            blobs: Vec::with_capacity(self.expected.len()),
            outside: 0,
            other_roots: 0,
            metadata: self.metadata,
        };
        let mut entries = self.expected;
        let listing = listing.strip_suffix(b"\0").ok_or(PROBE)?;
        let all = self.roots.values().any(|r| r == ".");
        let mut cursor = 0;
        for row in listing.split(|b| *b == 0) {
            let mut parts = row.splitn(2, |b| *b == b'\t');
            let header = parts.next().ok_or(PROBE)?;
            let header_end = cursor + header.len();
            cursor += row.len() + 1;
            let path = parts.next().filter(|p| !p.is_empty()).ok_or(PROBE)?;
            let mut fields = header.split(|b| *b == b' ');
            let (mode, kind, hash) = (
                fields.next().ok_or(PROBE)?,
                fields.next().ok_or(PROBE)?,
                fields.next().ok_or(PROBE)?,
            );
            if fields.next().is_some()
                || !oid(hash, width)
                || !matches!(
                    (mode, kind),
                    (b"100644" | b"100755" | b"120000", b"blob") | (b"160000", b"commit")
                )
            {
                return Err(PROBE);
            }
            // Check the entire repository path before filtering by a literal
            // root. A case or Unicode alias may differ in the root itself.
            let folded = std::str::from_utf8(path).ok().and_then(|p| key(p).ok());
            let Some((expected, target)) = folded.as_ref().and_then(|k| entries.get_mut(k)) else {
                if all
                    || self.roots.values().any(|r| {
                        path.strip_prefix(r.as_bytes())
                            .is_some_and(|s| s.starts_with(b"/"))
                    })
                {
                    if folded.is_none() {
                        return Err(MISMATCH);
                    }
                    out.outside += 1;
                } else {
                    out.other_roots += 1;
                }
                continue;
            };
            if path != expected.as_bytes() || !matches!(mode, b"100644" | b"100755") {
                return Err(MISMATCH);
            }
            out.blobs
                .push((target.take().ok_or(MISMATCH)?, header_end - width));
        }
        if entries.is_empty() || out.blobs.len() != entries.len() {
            return Err(MISMATCH);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn record(mode: &str, path: &str) -> Vec<u8> {
        format!("{mode} {}\t{path}\0", "a".repeat(40)).into_bytes()
    }
    #[test]
    fn substitution_is_bound_to_one_leaf_including_order_modes_and_other_paths() {
        for width in [40, 64] {
            let roots = Roots::from([("base".into(), "src".into())]);
            let mut expected = Inventory::new(&roots).unwrap();
            expected.add("base", "Модуль.bsl", 0).unwrap();
            let raw = b"// draft\r\n";
            let image = |id: &str| {
                format!(
                "100644 blob {peer}\tother\0100755 blob {id}\tsrc/Модуль.bsl\0100644 blob {peer}\tsrc/tail\0",
                peer="a".repeat(width))
            };
            let original = image(&"a".repeat(width));
            let matched = expected.bind(original.as_bytes(), width).unwrap();
            let offset = matched.blobs[0].1;
            let pin = substituted(original.as_bytes(), offset, width, raw).unwrap();
            let wanted = image(&blob_id(raw, width).unwrap());
            assert_eq!(pin, <[u8; 32]>::from(Sha256::digest(wanted.as_bytes())));
            for changed in [
                wanted.replace("100755", "100644"),
                wanted.replace("tail", "other"),
                wanted.replace(&"a".repeat(width), &"b".repeat(width)),
            ] {
                assert_ne!(pin, <[u8; 32]>::from(Sha256::digest(changed.as_bytes())));
            }
            assert_eq!(
                substituted(original.as_bytes(), usize::MAX, width, raw),
                Err(PROBE)
            );
        }
    }
    #[test]
    fn paths_are_exact_in_each_root_and_all_unmatched_entries_are_counted() {
        let roots = Roots::from([
            ("base".into(), "src".into()),
            ("ext".into(), "addon".into()),
        ]);
        let mut pending = Inventory::new(&roots).unwrap();
        pending.add("base", "Общий.bsl", 1).unwrap();
        pending.add("ext", "Общий.bsl", 2).unwrap();
        let image = [
            "addon/Общий.bsl",
            "src/ignored",
            "src/Общий.bsl",
            "src-other/unrelated",
        ]
        .map(|p| record("100644 blob", p))
        .concat();
        let matched = pending.bind(&image, 40).unwrap();
        assert_eq!(
            matched.blobs.iter().map(|p| p.0).collect::<Vec<_>>(),
            [2, 1]
        );
        assert_eq!((matched.outside, matched.other_roots), (1, 1));
        assert!(Inventory::<()>::new(&Roots::from([
            ("base".into(), ".".into()),
            ("other".into(), "child".into())
        ]))
        .is_err());
    }
    #[test]
    fn alias_of_a_retained_path_cannot_hide_outside_the_layer_prefix() {
        let roots = Roots::from([("base".into(), "Src".into())]);
        let image = ["Src/Отчёт.bsl", "src/ОТЧЁТ.bsl"]
            .map(|name| record("100644 blob", name))
            .concat();
        let mut pending = Inventory::new(&roots).unwrap();
        pending.add("base", "Отчёт.bsl", ()).unwrap();
        assert!(pending.bind(&image, 40).is_err());
    }

    #[test]
    fn rejects_aliases_symlinks_gitlinks_missing_and_truncated_entries() {
        let roots = Roots::from([("base".into(), ".".into())]);
        let good = record("100755 blob", "Foo");
        for image in [
            record("120000 blob", "Foo"),
            record("160000 commit", "Foo"),
            record("100644 blob", "foo"),
            [good.clone(), record("100644 blob", "FOO")].concat(),
            record("100644 blob", "Other"),
            [good.clone(), good.clone()].concat(),
            good[..good.len() - 1].to_vec(),
            b"bad\0".to_vec(),
        ] {
            let mut pending = Inventory::new(&roots).unwrap();
            pending.add("base", "Foo", ()).unwrap();
            assert!(pending.bind(&image, 40).is_err());
        }
        let mut pending = Inventory::new(&roots).unwrap();
        pending.add("base", ".git/index", ()).unwrap();
        pending.add("base", "Foo", ()).unwrap();
        assert_eq!(pending.bind(&good, 40).unwrap().metadata, 1);
    }
    #[test]
    fn a_layer_cannot_start_inside_repository_metadata() {
        for name in [".git", ".git/overlay", ".GIT", ".Git/extensions"] {
            let roots = Roots::from([("base".into(), name.into())]);
            assert!(Inventory::<()>::new(&roots).is_err(), "root {name}");
        }
    }
    #[test]
    fn blob_identifiers_include_the_header_and_preserve_bom_and_terminators() {
        assert!(matches_blob(
            b"",
            b"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        ));
        let original = b"\xef\xbb\xbfA\r\n";
        let expected = format!("{:x}", Sha256::digest(b"blob 6\0\xef\xbb\xbfA\r\n"));
        assert!(matches_blob(original, expected.as_bytes()));
        assert!(!matches_blob(b"A\n", expected.as_bytes()));
    }
}
