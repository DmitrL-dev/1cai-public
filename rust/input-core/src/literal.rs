//! One bounded step per authorized request. Only the final reply may contain text.
#![forbid(unsafe_code)]
use super::{Entry, ErrorCode, Result, Session, MAX_CHUNK};
use serde::Serialize;
use sha2::{Digest, Sha256};

const FILE_LIMIT: usize = 256 * 1024;
const BEFORE: usize = 128;
const WIDTH: usize = 512;

#[derive(Debug, Serialize, PartialEq)]
struct Excerpt {
    line: usize,
    excerpt: String,
    truncated_before: bool,
    truncated_after: bool,
}

#[derive(Debug, Serialize)]
pub struct SearchReply<'a> {
    entry_id: usize,
    raw_sha256: &'a str,
    total_bytes: usize,
    offset: usize,
    next_offset: Option<usize>,
    status: &'static str,
    first_match: Option<Excerpt>,
}

pub(super) struct Scan {
    id: usize,
    query: String,
    digest: Sha256,
    offset: usize,
    valid: usize,
    invalid_utf8: bool,
    controls: bool,
    line: usize,
    found: Option<usize>,
}

// Both ends refer to boundaries in the already validated UTF-8 prefix.
fn window(bytes: &[u8], mut start: usize, mut end: usize) -> Result<&str> {
    while start < end && bytes[start] & 0xc0 == 0x80 {
        start += 1;
    }
    while end < bytes.len() && end > start && bytes[end] & 0xc0 == 0x80 {
        end -= 1;
    }
    std::str::from_utf8(&bytes[start..end]).map_err(|_| ErrorCode::InternalError)
}

fn excerpt(text: &[u8], pos: usize, line: usize) -> Result<Excerpt> {
    // One extra scalar on either side distinguishes truncation from a line boundary.
    let left = window(text, pos.saturating_sub(4 * (BEFORE + 1)), pos)?
        .rsplit(['\n', '\r'])
        .next()
        .unwrap_or_default();
    let right = window(text, pos, text.len().min(pos + 4 * (WIDTH + 1)))?
        .split(['\n', '\r'])
        .next()
        .unwrap_or_default();
    let start = left
        .char_indices()
        .rev()
        .nth(BEFORE - 1)
        .map_or(0, |(i, _)| i);
    let mut chars = left[start..].chars().chain(right.chars());
    let excerpt = chars.by_ref().take(WIDTH).collect();
    Ok(Excerpt {
        line,
        excerpt,
        truncated_before: start != 0,
        truncated_after: chars.next().is_some(),
    })
}

impl Scan {
    fn new(id: usize, query: &str) -> Result<Self> {
        if query.is_empty() || query.len() > 256 || query.bytes().any(|b| b < 32 && b != 9) {
            return Err(ErrorCode::InvalidRequest);
        }
        Ok(Self {
            id,
            query: query.into(),
            digest: Sha256::new(),
            offset: 0,
            valid: 0,
            invalid_utf8: false,
            controls: false,
            line: 1,
            found: None,
        })
    }

    fn inspect(&mut self, text: &[u8], last: bool) -> Result<()> {
        if self.invalid_utf8 {
            return Ok(());
        }
        // An incomplete scalar at a block boundary is retried on the next step.
        let start = self.valid;
        self.valid = match std::str::from_utf8(&text[start..]) {
            Ok(_) => text.len(),
            Err(e) if !last && e.error_len().is_none() => start + e.valid_up_to(),
            Err(_) => {
                self.invalid_utf8 = true;
                return Ok(());
            }
        };
        let text = &text[..self.valid];
        self.controls |= text[start..]
            .iter()
            .any(|&b| b < 32 && !matches!(b, 9 | 10 | 13));
        if self.controls || self.found.is_some() {
            return Ok(());
        }
        let part = window(text, start.saturating_sub(self.query.len() - 1), self.valid)?;
        self.found = part.find(&self.query).map(|i| self.valid - part.len() + i);
        // A crossing match cannot contain a line break, so no line count is undone.
        for i in start..self.found.unwrap_or(self.valid) {
            if text[i] == b'\r' || (text[i] == b'\n' && (i == 0 || text[i - 1] != b'\r')) {
                self.line += 1;
            }
        }
        Ok(())
    }

    fn step<'a>(&mut self, entry: &'a Entry) -> Result<SearchReply<'a>> {
        let bytes = &entry.bytes;
        let offset = self.offset;
        self.offset = bytes.len().min(offset + MAX_CHUNK);
        let last = self.offset == bytes.len();
        self.digest.update(&bytes[offset..self.offset]);
        let raw = &bytes[..self.offset];
        let text = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw);
        self.inspect(text, last)?;
        if last
            && format!("{:x}", std::mem::take(&mut self.digest).finalize()) != entry.info.raw_sha256
        {
            return Err(ErrorCode::HashMismatch);
        }
        let (status, first_match) = if !last {
            ("more", None)
        } else if self.invalid_utf8 {
            ("invalid_utf8", None)
        } else if self.controls {
            ("controls", None)
        } else if let Some(pos) = self.found {
            ("hit", Some(excerpt(text, pos, self.line)?))
        } else {
            ("missing", None)
        };
        Ok(SearchReply {
            entry_id: self.id,
            raw_sha256: &entry.info.raw_sha256,
            total_bytes: bytes.len(),
            offset,
            next_offset: (!last).then_some(self.offset),
            status,
            first_match,
        })
    }
}

impl Session {
    pub fn search_entry(
        &mut self,
        entry_id: usize,
        offset: usize,
        query: &str,
    ) -> Result<SearchReply<'_>> {
        let entry = self
            .entries
            .get(entry_id)
            .ok_or(ErrorCode::InvalidRequest)?;
        let ext = entry.info.path.rsplit_once('.').map_or("", |(_, ext)| ext);
        if !["bsl", "os", "bsp"]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
        {
            return Err(ErrorCode::InvalidRequest);
        }
        if entry.bytes.len() > FILE_LIMIT {
            return Err(ErrorCode::LimitExceeded);
        }
        let mut scan = match &self.scan {
            Some(s) if s.id == entry_id && s.offset == offset && s.query == query => {
                self.scan.take().unwrap()
            }
            None if offset == 0 => Scan::new(entry_id, query)?,
            _ => return Err(ErrorCode::InvalidState),
        };
        let result = scan.step(entry)?;
        if result.next_offset.is_some() {
            self.scan = Some(scan);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sha256, EntryInfo};

    fn file(raw: &[u8]) -> Entry {
        Entry {
            info: EntryInfo {
                entry_id: 0,
                path: "Модуль.bsl".into(),
                size_bytes: raw.len(),
                raw_sha256: sha256(raw),
            },
            bytes: raw.into(),
        }
    }

    fn run(raw: &[u8], query: &str) -> (&'static str, Option<Excerpt>) {
        let entry = file(raw);
        let mut scan = Scan::new(0, query).unwrap();
        loop {
            let reply = scan.step(&entry).unwrap();
            if reply.next_offset.is_none() {
                return (reply.status, reply.first_match);
            }
            assert_eq!(reply.offset + MAX_CHUNK, reply.next_offset.unwrap());
            assert_eq!(reply.status, "more");
            assert!(reply.first_match.is_none());
        }
    }

    #[test]
    fn unicode_overlap_and_excerpt_are_independent_of_byte_alignment() {
        let needle = "😀Привет\t";
        for pos in MAX_CHUNK - 22..=MAX_CHUNK + 4 {
            let raw = format!(
                "\u{feff}a\rb\r\nc\n{}{}{}{}",
                " ".repeat(pos - 10),
                needle,
                "ю".repeat(600),
                needle
            );
            let (status, hit) = run(raw.as_bytes(), needle);
            assert_eq!(status, "hit");
            assert_eq!(
                hit.unwrap(),
                Excerpt {
                    line: 4,
                    excerpt: format!(
                        "{}{}{}",
                        " ".repeat(128),
                        needle,
                        "ю".repeat(512 - 128 - needle.chars().count())
                    ),
                    truncated_before: true,
                    truncated_after: true
                }
            );
        }
    }

    #[test]
    fn crlf_can_span_steps_and_utf8_bom_is_removed_once() {
        let raw = format!("{}\r\n\u{feff}needle\rnext", "x".repeat(MAX_CHUNK - 1));
        let hit = run(raw.as_bytes(), "needle").1.unwrap();
        assert_eq!((hit.line, hit.excerpt.as_str()), (2, "\u{feff}needle"));
        assert!(!hit.truncated_before && !hit.truncated_after);
        let hit = run("\u{feff}\u{feff}Привет".as_bytes(), "Привет")
            .1
            .unwrap();
        assert_eq!(hit.excerpt, "\u{feff}Привет");
    }

    #[test]
    fn no_early_disclosure_and_utf8_errors_take_priority() {
        let mut raw = b"needle".to_vec();
        raw.resize(MAX_CHUNK + 1, b'a');
        raw.push(0);
        assert_eq!(run(&raw, "needle"), ("controls", None));
        raw.extend([0xe2, 0x82]);
        assert_eq!(run(&raw, "needle"), ("invalid_utf8", None));
        assert_eq!(run(b"", "x"), ("missing", None));
        assert_eq!(run(b"ordinary", ".*"), ("missing", None));
        let mut entry = file(b"x");
        entry.info.raw_sha256 = "0".repeat(64);
        assert_eq!(
            Scan::new(0, "x").unwrap().step(&entry).unwrap_err(),
            ErrorCode::HashMismatch
        );
    }

    #[test]
    fn query_and_excerpt_limits_count_bytes_and_scalars_respectively() {
        for q in ["", "\n", "x\r", "\0", &"я".repeat(129)] {
            assert_eq!(Scan::new(0, q).err(), Some(ErrorCode::InvalidRequest));
        }
        let term = "я".repeat(128);
        for left in [127, 128, 129, 800] {
            let raw = format!("{}{}{}", "😀".repeat(left), term, "ю".repeat(256));
            let hit = run(raw.as_bytes(), &term).1.unwrap();
            assert_eq!(hit.truncated_before, left > 128);
            assert!(!hit.truncated_after);
            assert_eq!(hit.excerpt.chars().count(), left.min(128) + 384);
        }
    }
}
