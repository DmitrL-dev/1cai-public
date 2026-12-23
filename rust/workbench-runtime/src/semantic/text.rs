//! Case-sensitive literal occurrences, including comments and strings.
//! Persist a membership filter and counts for at most one paged search.
//! Every displayed occurrence is checked against authorized module bytes.
mod pages;
use super::{check, hex, query::Page, Capture, Entry, Failure, Result, Store, LIMITS, MAX_FILES};
use crate::{digest, path_key};
use memchr::{memchr2_iter, memmem::Finder};
use rentgen_workbench_index::Digest;
use serde::Serialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

pub const PROFILE: &str = "module-literal-v1";
pub fn storage_scope(scope: Digest) -> Digest {
    digest(&[PROFILE.as_bytes(), b"\0symbols256-gram12-step3\0", &scope].concat())
}
pub fn counts_scope(scope: Digest) -> Digest {
    digest(&[PROFILE.as_bytes(), b"\0page-counts-v1\0", &scope].concat())
}

pub struct Request<'a> {
    pub scope: Digest,
    pub snapshot: Digest,
    pub cache: &'a Path,
    pub name: &'a str,
    pub offset: usize,
}
#[derive(Debug, Serialize)]
pub struct Reply {
    pub profile: &'static str,
    pub scope: String,
    pub snapshot: String,
    pub query_sha256: String,
    pub scanned: usize,
    pub reused: usize,
    pub read_modules: usize,
    pub read_bytes: usize,
    pub modules: usize,
    pub total_matches: usize,
    pub rows: Vec<Value>,
    pub next_offset: Option<usize>,
}

// Exact membership of ASCII and the first 128 Cyrillic code points.
// Other scripts use the byte window filter or a direct search.
const SYMBOLS: usize = 32;
fn slot(c: char) -> Option<usize> {
    match c as usize {
        i @ 0..=127 => Some(i),
        i @ 0x400..=0x47f => Some(i - 0x400 + 128),
        _ => None,
    }
}
// Sample every third 12-byte window and try all three query alignments.
// Every true match has one alignment with no missing windows. Collisions
// only increase candidate reads. Short terms still get the symbol filter.
const STEP: usize = 3;
const WINDOW: usize = 12;
fn capacity(bytes: usize) -> usize {
    SYMBOLS + bytes.div_ceil(20).clamp(64, 131072)
}
fn index(window: &[u8], bytes: usize) -> (usize, u8) {
    let word = u64::from_le_bytes(window[..8].try_into().unwrap())
        ^ u64::from_le_bytes(window[4..].try_into().unwrap()).rotate_left(19);
    let hash = word.wrapping_mul(0x9e3779b97f4a7c15);
    let bit = (((hash >> 32) * (bytes * 8) as u64) >> 32) as usize;
    (bit / 8, 1 << (bit % 8))
}
fn symbols(text: &str) -> [u8; SYMBOLS] {
    // In valid UTF-8 D0/D1 always consume exactly one continuation byte.
    // Route that byte to the Cyrillic bank. Positions 128..256 are scratch
    // for other non-ASCII bytes. A single store records either alphabet.
    let mut seen = [0u8; 384];
    let mut previous = 0u8;
    for b in text.bytes() {
        let pos = if previous & 0xfe == 0xd0 {
            256 + (((previous & 1) << 6) | (b & 63)) as usize
        } else {
            b as usize
        };
        seen[pos] = 1;
        previous = b;
    }
    let mut flags = [0u8; SYMBOLS];
    for (i, &flag) in seen[..128].iter().chain(&seen[256..]).enumerate() {
        flags[i / 8] |= flag << (i % 8);
    }
    flags
}
fn append_filter(out: &mut Vec<u8>, text: &str, source: &impl Capture) -> Result<()> {
    let data = text.as_bytes();
    let start = out.len();
    out.reserve(capacity(data.len()));
    out.extend_from_slice(&symbols(text));
    out.resize(start + capacity(data.len()), 0);
    let bits = &mut out[start + SYMBOLS..];
    for (i, w) in data.windows(WINDOW).step_by(STEP).enumerate() {
        if i % 65536 == 0 {
            check(source)?;
        }
        let (idx, mask) = index(w, bits.len());
        bits[idx] |= mask;
    }
    Ok(())
}
fn may_contain(data: &[u8], needle: &str) -> bool {
    let (symbols, bits) = data.split_at(SYMBOLS);
    needle
        .chars()
        .filter_map(slot)
        .all(|i| symbols[i / 8] & (1 << (i % 8)) != 0)
        && (0..STEP).any(|shift| {
            needle
                .as_bytes()
                .windows(WINDOW)
                .skip(shift)
                .step_by(STEP)
                .all(|w| {
                    let (idx, mask) = index(w, bits.len());
                    bits[idx] & mask != 0
                })
        })
}

fn occurrences(
    text: &str,
    finder: &Finder<'_>,
    mut emit: impl FnMut(usize, usize) -> Result<()>,
) -> Result<()> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let data = text.as_bytes();
    let (mut cursor, mut counted, mut line, mut column) = (0, 0, 1, 1);
    while let Some(pos) = finder.find(&data[cursor..]) {
        let at = cursor + pos;
        // Both ends lie at scalar boundaries, even when the previous match
        // overlapped this one. Treat a CRLF pair as a single line break.
        let mut start = counted;
        for b in memchr2_iter(b'\r', b'\n', &data[counted..at]).map(|x| x + counted) {
            if data[b] == b'\r' || b == 0 || data[b - 1] != b'\r' {
                line += 1;
            }
            column = 1;
            start = b + 1;
        }
        column += text[start..at].chars().count();
        emit(line, column)?;
        counted = at;
        cursor = at + 1;
    }
    Ok(())
}

impl Request<'_> {
    pub fn run(&self, source: &mut impl Capture) -> Result<Reply> {
        self.execute(source, true)
    }

    /// Reference mode for paired measurement. Read every module and do not
    /// open or write a cache. Never selected implicitly on an error.
    pub fn full_scan(&self, source: &mut impl Capture) -> Result<Reply> {
        self.execute(source, false)
    }

    fn execute(&self, source: &mut impl Capture, indexed: bool) -> Result<Reply> {
        let name = self.name;
        if name.trim().is_empty()
            || name.len() > 256
            || name.chars().any(char::is_control)
            || self.offset > LIMITS.facts
        {
            return Err(Failure::InvalidQuery);
        }
        check(source)?;
        source.authorize()?;
        let mut inventory = BTreeMap::new();
        let mut bytes = 0usize;
        let mut modules = 0usize;
        for entry in source.inventory()? {
            if inventory.len() >= MAX_FILES {
                return Err(Failure::Limit);
            }
            let path = path_key(&entry.path)?;
            let module = path.ends_with(".bsl") || path.ends_with(".os") || path.ends_with(".bsp");
            if module {
                modules += 1;
                bytes = bytes.checked_add(entry.size).ok_or(Failure::Limit)?;
                if modules > LIMITS.modules
                    || entry.size > 16 * 1024 * 1024
                    || bytes > 1024 * 1024 * 1024
                {
                    return Err(Failure::Limit);
                }
            }
            if inventory.insert(path, module.then_some(entry)).is_some() {
                return Err(Failure::InvalidSource);
            }
        }
        check(source)?;
        let store = indexed
            .then(|| Store::acquire(self.cache, storage_scope(self.scope)))
            .transpose()?;
        let pages = if indexed && self.offset != 0 {
            pages::load(self, &inventory, modules)?
        } else {
            None
        };
        let image = store
            .as_ref()
            .filter(|_| pages.is_none())
            .map(Store::load)
            .transpose()?
            .unwrap_or_default();
        let records = store
            .as_ref()
            .and_then(|s| s.parse(&image).ok())
            .unwrap_or_default();
        let cached = |file: &Entry| {
            records
                .entries
                .get(file.path.as_str())
                .filter(|(sha, bits)| *sha == file.sha && bits.len() == capacity(file.size))
                .map(|(_, bits)| *bits)
        };
        let publish = store.is_some()
            && pages.is_none()
            && (image.is_empty()
                || records.snapshot != self.snapshot
                || records.entries.len() != modules
                || inventory.values().flatten().any(|e| cached(e).is_none()));
        let mut out = store
            .as_ref()
            .filter(|_| publish)
            .map(|s| s.start(self.snapshot));
        let finder = Finder::new(name.as_bytes());
        let (mut scanned, mut reused, mut read_modules, mut read_bytes, mut total_matches) =
            (0, 0, 0, 0, 0);
        let mut page = Page::new(self.offset, source.page_bytes());
        let mut counts = if indexed && pages.is_none() {
            vec![0u32; modules]
        } else {
            Vec::new()
        };
        for (pos, entry) in inventory.values().flatten().enumerate() {
            check(source)?;
            let bits = cached(entry);
            let known = pages.as_ref().map(|c| c[pos] as usize);
            if let Some(n) = known {
                reused += 1;
                if page.skip_group(n) {
                    total_matches += n;
                    continue;
                }
            } else if let Some(data) = bits {
                reused += 1;
                if let Some(buf) = &mut out {
                    Store::record(buf, &entry.path, entry.sha, |buf| {
                        buf.extend_from_slice(data);
                        Ok(())
                    })?;
                }
                if entry.size < name.len() || !may_contain(data, name) {
                    continue;
                }
            } else {
                scanned += 1;
            }
            let data = source.read(entry)?;
            if entry.size != data.len()
                || digest(&data) != entry.sha
                || memchr::memchr(0, &data).is_some()
            {
                return Err(Failure::InvalidSource);
            }
            let text = simdutf8::basic::from_utf8(&data).map_err(|_| Failure::InvalidSource)?;
            read_bytes += entry.size;
            read_modules += 1;
            if bits.is_none() {
                if let Some(buf) = &mut out {
                    Store::record(buf, &entry.path, entry.sha, |buf| {
                        append_filter(buf, text, source)
                    })?;
                }
            }
            let before = total_matches;
            occurrences(text, &finder, |line, column| {
                if total_matches % 1024 == 0 {
                    check(source)?;
                }
                if total_matches >= LIMITS.facts {
                    return Err(Failure::Limit);
                }
                total_matches += 1;
                page.push(|| {
                    json!({"kind":"text","path":entry.path,"sha256":hex(entry.sha),
                    "line":line,"column":column,"length":name.chars().count()})
                })
            })?;
            let found = total_matches - before;
            if let Some(n) = known {
                if found != n {
                    return Err(Failure::Corrupt);
                }
            } else if indexed {
                counts[pos] = found as u32;
            }
        }
        let (rows, next_offset) = page.finish(self.offset)?;
        drop(records);
        drop(image);
        check(source)?;
        source.finish()?;
        check(source)?;
        if let (Some(store), Some(out)) = (&store, out) {
            store.commit(&out, &mut || {
                check(source)?;
                source.authorize()
            })?;
        }
        if indexed && pages.is_none() && (next_offset.is_some() || total_matches > 200) {
            pages::save(self, &inventory, &counts, source)?;
        }
        check(source)?;
        source.authorize()?;
        Ok(Reply {
            profile: PROFILE,
            scope: hex(self.scope),
            snapshot: hex(self.snapshot),
            query_sha256: hex(digest(name.as_bytes())),
            scanned,
            reused,
            read_modules,
            read_bytes,
            modules,
            total_matches,
            rows,
            next_offset,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hits(text: &str, needle: &str) -> Vec<(usize, usize)> {
        let mut rows = vec![];
        occurrences(text, &Finder::new(needle), |l, c| {
            rows.push((l, c));
            Ok(())
        })
        .unwrap();
        rows
    }

    #[test]
    fn byte_membership_equals_scalar_membership_for_both_alphabets() {
        for c in (0..=0x500)
            .filter_map(char::from_u32)
            .chain(['😀', '𐀀', '界', '€'])
        {
            for sample in [c.to_string(), format!("😀{c}ё{c}АA{c}"), format!("{c}{c}")] {
                let mut expected = [0; SYMBOLS];
                for i in sample.chars().filter_map(slot) {
                    expected[i / 8] |= 1 << (i % 8);
                }
                assert_eq!(symbols(&sample), expected);
            }
        }
    }

    #[test]
    fn overlapping_scalars_bom_and_all_line_endings() {
        let s = "\u{feff}яяя\r\n😀яяяя\rяя\nяя";
        assert_eq!(
            hits(s, "яя"),
            [(1, 1), (1, 2), (2, 2), (2, 3), (2, 4), (3, 1), (4, 1)]
        );
        assert_eq!(hits("aaa", "aa"), [(1, 1), (1, 2)]);
        assert_eq!(hits("𐀀е\u{301}ж ёж", "ёж"), [(1, 6)]);
        assert!(hits("ß", "ss").is_empty());
        assert!(hits("Проба", "проба").is_empty());
        assert_eq!(
            hits("\n\n// API()\r\nx=\"API()\";", "API"),
            [(3, 4), (4, 4)]
        );
    }

    #[test]
    fn every_substring_matches_a_naive_scalar_oracle() {
        let mut s = String::new();
        let parts = [
            "А", "😀", "А", "\r", "\n", "B", "а", "\r\n", "/", "C", "Ы", "\r\n\r",
        ];
        let mut seed = 11u32;
        for _ in 0..450 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            s.push_str(parts[seed as usize % parts.len()]);
        }
        let lines = s.replace("\r\n", "\n").replace('\r', "\n");
        let mut terms = std::collections::BTreeSet::new();
        for line in lines.split('\n') {
            let chars: Vec<_> = line.chars().collect();
            for start in 0..chars.len() {
                for end in (start + 1)..=chars.len().min(start + 6) {
                    terms.insert(chars[start..end].iter().collect::<String>());
                }
            }
        }
        for term in terms {
            let mut expected = vec![];
            for (line_no, line) in lines.split('\n').enumerate() {
                for (col, (byte, _)) in line.char_indices().enumerate() {
                    if line[byte..].starts_with(&term) {
                        expected.push((line_no + 1, col + 1));
                    }
                }
            }
            assert_eq!(hits(&s, &term), expected);
        }
    }
}
