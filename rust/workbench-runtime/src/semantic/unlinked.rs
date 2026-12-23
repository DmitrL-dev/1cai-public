//! Re-read verified sources for a bounded page of unresolved form events.
//! Hints are lexical evidence only. They never become definition targets or
//! enter the persisted cache.
use super::{
    check, forms, query::Page, with_verified, Capture, Failure, Form, Inventory, Reply, Result,
};
use crate::{folded, path_key, scan};
use rentgen_workbench_index::Key;
use serde_json::json;
use std::{borrow::Cow, collections::BTreeMap};

// xml-rs advances its row only on LF. Keep CRLF intact and translate lone
// CRs for coordinates after verifying the original, byte-exact source.
fn physical_lines(bytes: &[u8]) -> Result<Cow<'_, str>> {
    let mut normalized = Cow::Borrowed(bytes);
    for i in memchr::memchr_iter(b'\r', bytes) {
        if bytes.get(i + 1) != Some(&b'\n') {
            normalized.to_mut()[i] = b'\n';
        }
    }
    match normalized {
        Cow::Borrowed(b) => std::str::from_utf8(b)
            .map(Cow::Borrowed)
            .map_err(|_| Failure::InvalidSource),
        Cow::Owned(b) => String::from_utf8(b)
            .map(Cow::Owned)
            .map_err(|_| Failure::InvalidSource),
    }
}

#[derive(Clone, Copy, Default, Eq, PartialEq, PartialOrd, Ord)]
enum Match {
    #[default]
    Absent,
    Fragment,
    Mention,
    Comment,
}
#[derive(Default)]
struct Hint {
    kind: Match,
    at: Option<usize>,
}
impl Hint {
    fn record(&mut self, kind: Match, line: usize) {
        if kind > self.kind {
            self.kind = kind;
            self.at = Some(line);
        }
    }
    fn reason(&self) -> &'static str {
        match self.kind {
            Match::Comment => "COMMENTED_DECLARATION",
            Match::Mention => "NAME_MENTION",
            Match::Fragment => "NAME_FRAGMENT",
            Match::Absent => "NAME_ABSENT",
        }
    }
}

fn commented_name(line: &str) -> Option<&str> {
    let comment = line.trim_start().strip_prefix("//")?.trim_start();
    let tail = scan::declaration_prefix(comment)?.trim_start();
    let (name, _) = tail.split_once('(')?;
    let name = name.trim_end();
    crate::edt::identifier(name).then_some(name)
}

fn observe(text: &str, hints: &mut BTreeMap<String, Hint>) {
    let mut n = 0usize;
    scan::rows(text.trim_start_matches('\u{feff}'), |line, _| {
        n += 1;
        if let Some(name) = commented_name(line) {
            if let Some(h) = hints.get_mut(&folded(name)) {
                h.record(Match::Comment, n);
            }
        }
        let lower = folded(line);
        for word in lower
            .split(|c| !scan::ident_part(c))
            .filter(|s| !s.is_empty())
        {
            if let Some(h) = hints.get_mut(word) {
                h.record(Match::Mention, n);
            }
        }
        for (key, h) in hints.iter_mut() {
            if h.kind == Match::Absent && lower.contains(key.as_str()) {
                h.record(Match::Fragment, n);
            }
        }
        Some(())
    });
}

pub(super) fn explain(
    reply: &mut Reply,
    offset: usize,
    source: &mut impl Capture,
    files: &Inventory,
    forms: &BTreeMap<Key, Form>,
) -> Result<()> {
    // The underlying stream is sorted by form. Never search a same-named
    // module or an unrelated layer, even when a declaration looks plausible.
    let mut rows = std::mem::take(&mut reply.rows);
    let mut page = Page::new(0, source.page_bytes());
    for group in rows.chunk_by_mut(|a, b| a["path"] == b["path"]) {
        if page.overflowed() {
            break;
        }
        check(source)?;
        let id = path_key(group[0]["path"].as_str().ok_or(Failure::Corrupt)?)?;
        let form = forms.get(&id).ok_or(Failure::Corrupt)?;
        let entry = files.get(&id).ok_or(Failure::Corrupt)?;
        let lines = with_verified(source, entry, |bytes| {
            let mut lines = Vec::new();
            let text = physical_lines(bytes)?;
            let events = forms::parse_located(&entry.path, &text, |line| lines.push(line))?;
            if events != form.events {
                return Err(Failure::Corrupt);
            }
            Ok(lines)
        })?;
        let mut hints = BTreeMap::<String, Hint>::new();
        for row in group.iter() {
            if row["unresolved"] == "FORM_HANDLER_NOT_FOUND" {
                hints
                    .entry(folded(row["name"].as_str().ok_or(Failure::Corrupt)?))
                    .or_default();
            }
        }
        if !hints.is_empty() {
            check(source)?;
            let module = files.get(&form.module).ok_or(Failure::Corrupt)?;
            with_verified(source, module, |bytes| {
                observe(
                    std::str::from_utf8(bytes).map_err(|_| Failure::InvalidSource)?,
                    &mut hints,
                );
                Ok(())
            })?;
        }
        for row in group {
            let ordinal = row["event_ordinal"]
                .as_u64()
                .and_then(|n| n.checked_sub(1))
                .ok_or(Failure::Corrupt)? as usize;
            let line = lines.get(ordinal).ok_or(Failure::Corrupt)?;
            let name = form.events.names.get(ordinal).ok_or(Failure::Corrupt)?;
            if row["name"] != *name {
                return Err(Failure::Corrupt);
            }
            let hint = hints.get(&folded(name));
            page.push(|| {
                let mut item = row.take();
                item["form_line"] = json!(line);
                item["hint_line"] = json!(hint.and_then(|h| h.at));
                let evidence = hint
                    .map(|h| json!(h.reason()))
                    .unwrap_or_else(|| item["unresolved"].clone());
                item["evidence"] = evidence;
                item
            })?;
        }
    }
    // Additional fields count against the same transport budget.
    let (rows, next) = page.finish(offset)?;
    reply.rows = rows;
    reply.next_offset = next.or(reply.next_offset);
    Ok(())
}
