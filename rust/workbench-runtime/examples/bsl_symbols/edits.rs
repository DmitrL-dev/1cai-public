//! Exercise unsaved changes on the public sample without touching its sources.
//! One cache is reopened for the original, edited and restored inventories.
use super::{
    corpus::Corpus,
    positions::{lines, locations, table, Span, Symbols},
    protocol::{Client, Result},
    sample::{Case, ROWS, SNAPSHOT},
};
use rentgen_workbench_runtime::{
    digest, key,
    semantic::{self, hex, Capture, Entry, Query, Request},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    path::Path,
};

pub struct Change {
    pub source: String,
    pub added: BTreeMap<String, Span>,
}

// These declarations are test inputs, not generated fixes or runnable handlers.
fn append(source: &str, events: &[String]) -> Result<Change> {
    let mut text = source.to_owned();
    text.push_str("\n\n");
    let mut line = lines(&text).len() as u32 - 1;
    let mut added = BTreeMap::new();
    let start = "Процедура ".encode_utf16().count() as u32;
    for name in events.iter().collect::<BTreeSet<_>>() {
        if !name
            .chars()
            .next()
            .is_some_and(|c| c == '_' || c.is_alphabetic())
            || !name.chars().all(|c| c == '_' || c.is_alphanumeric())
        {
            return Err("EDIT_NAME");
        }
        let end = start + name.encode_utf16().count() as u32;
        added.insert(name.clone(), Span { line, start, end });
        writeln!(text, "Процедура {name}()\nКонецПроцедуры").map_err(|_| "EDIT_SOURCE")?;
        line += 2;
    }
    Ok(Change {
        source: text,
        added,
    })
}

struct View<'a> {
    files: &'a mut Corpus,
    overlay: BTreeMap<&'a str, &'a Change>,
}
impl Capture for View<'_> {
    fn authorize(&mut self) -> semantic::Result<()> {
        Ok(())
    }
    fn inventory(&mut self) -> semantic::Result<Vec<Entry>> {
        let mut rows = self.files.inventory()?;
        for entry in &mut rows {
            if let Some(change) = self.overlay.get(entry.path.as_str()) {
                entry.sha = digest(change.source.as_bytes());
                entry.size = change.source.len();
            }
        }
        Ok(rows)
    }
    fn read(&mut self, entry: &Entry) -> semantic::Result<Vec<u8>> {
        if let Some(change) = self.overlay.get(entry.path.as_str()) {
            return Ok(change.source.as_bytes().to_vec());
        }
        self.files.read(entry)
    }
}

impl View<'_> {
    fn fetch(&mut self, cache: &Path, all: bool, scans: usize) -> Result<Vec<Value>> {
        let mut hasher = Sha256::new();
        for file in self.inventory().map_err(|_| "INVENTORY")? {
            hasher.update(file.path.as_bytes());
            hasher.update([0]);
            hasher.update(file.sha);
        }
        let snapshot = hasher.finalize().into();
        let original = self.overlay.is_empty();
        if (hex(snapshot) == SNAPSHOT) != original {
            return Err("OVERLAY_SNAPSHOT");
        }
        let mut rows = Vec::new();
        loop {
            let offset = rows.len();
            let query = if all {
                Query::Handlers
            } else {
                Query::Unlinked
            };
            let result = Request {
                cache,
                scope: [8; 32],
                snapshot,
                query,
                offset,
            }
            .run(self)
            .map_err(|_| "OVERLAY_QUERY")?;
            if result.counts.handlers != 5104
                || result.counts.linked != if original { 5022 } else { 5104 }
                || result.scanned != if offset == 0 { scans } else { 0 }
                || result.scanned + result.reused != 2984
            {
                return Err("OVERLAY_COUNTS");
            }
            rows.extend(result.rows);
            let Some(next) = result.next_offset else {
                break;
            };
            if next <= offset || next != rows.len() || next >= 5104 {
                return Err("OVERLAY_PAGES");
            }
        }
        if all {
            if rows.len() != 5104 {
                return Err("OVERLAY_HANDLERS");
            }
        } else if !original || hex(digest(&serde_json::to_vec(&rows).map_err(|_| "SERDE")?)) != ROWS
        {
            return Err("RESTORE_DRIFT");
        }
        Ok(rows)
    }
}

/// Every previously resolved event must keep its line. The only permitted
/// changes are the affected module digests and the 82 new bindings.
fn expected(rows: &mut [Value], changes: &BTreeMap<&str, &Change>) -> Result<()> {
    let hashes: BTreeMap<_, _> = changes
        .iter()
        .map(|(path, c)| (*path, hex(digest(c.source.as_bytes()))))
        .collect();
    let mut fixed = 0;
    for row in rows {
        let path = row["module"].as_str().ok_or("MODULE")?;
        if let Some(change) = changes.get(path) {
            let hash = hashes[path].clone();
            if row["unresolved"] == "FORM_HANDLER_NOT_FOUND" && row["line"].is_null() {
                let name = key(row["name"].as_str().ok_or("NAME")?);
                let target = change.added.get(name.as_ref()).ok_or("EDIT_TARGET")?;
                row["unresolved"] = Value::Null;
                row["line"] = json!(target.line + 1);
                fixed += 1;
            }
            row["module_sha256"] = json!(hash);
        }
    }
    if fixed != 82 {
        return Err("EDIT_COUNT");
    }
    Ok(())
}

pub fn prepare(root: &Path, cache: &Path, cases: &[Case]) -> Result<Vec<Change>> {
    let mut files = Corpus {
        root: root.to_owned(),
        entries: vec![],
    };
    files.walk(root, false);
    files.entries.sort_by(|a, b| a.path.cmp(&b.path));
    let mut view = View {
        files: &mut files,
        overlay: BTreeMap::new(),
    };
    view.fetch(cache, false, 2984)?;
    let original = view.fetch(cache, true, 0)?;
    let mut rows = original.clone();
    let changes = cases
        .iter()
        .map(|case| append(&case.source, &case.events))
        .collect::<Result<Vec<_>>>()?;
    if changes
        .iter()
        .map(|change| change.added.len())
        .sum::<usize>()
        != 32
    {
        return Err("EDIT_METHODS");
    }
    view.overlay = cases
        .iter()
        .zip(&changes)
        .map(|(case, c)| (case.path.as_str(), c))
        .collect();
    expected(&mut rows, &view.overlay)?;
    if view.fetch(cache, true, 14)? != rows {
        return Err("EDIT_DRIFT");
    }
    view.overlay.clear();
    view.fetch(cache, false, 14)?;
    if view.fetch(cache, true, 0)? != original {
        return Err("RESTORE_MODULE");
    }
    Ok(changes)
}

/// Positions from the initial language-server exchange, kept only in memory.
/// Negative answers matter as much as hits when the document moves by one line.
pub struct CallbackSet {
    pub name: String,
    pub declaration: Span,
    pub definitions: Vec<(Span, bool)>,
    pub references: Vec<Span>,
}

fn offset_span(span: Span, offset: u32) -> Span {
    Span {
        line: span.line + offset,
        ..span
    }
}

fn change_document(
    client: &mut Client,
    uri: &str,
    version: u32,
    body: &str,
    expected: &Symbols,
) -> Result<()> {
    let body = body.strip_prefix('\u{feff}').unwrap_or(body);
    client.notify(
        "textDocument/didChange",
        json!({"textDocument":{"uri":uri,"version":version},
        "contentChanges":[{"text":body}]}),
    )?;
    let result = client.request(
        "textDocument/documentSymbol",
        json!({"textDocument":{"uri":uri}}),
    )?;
    if &table(&result, &lines(body))? != expected {
        return Err(match version {
            2 => "LSP_EDIT",
            3 => "LSP_REVERT",
            4 => "LSP_SHIFT",
            _ => "LSP_RESTORE",
        });
    }
    Ok(())
}

fn check_callbacks(
    client: &mut Client,
    uri: &str,
    body: &str,
    offset: u32,
    callbacks: &[CallbackSet],
) -> Result<usize> {
    let rows = lines(body);
    let mut checked = 0;
    for group in callbacks {
        let point = offset_span(group.declaration, offset);
        for &(site, bound) in &group.definitions {
            let site = offset_span(site, offset);
            let result = client.request(
                "textDocument/definition",
                json!({"textDocument":{"uri":uri},
                    "position":{"line":site.line,"character":site.start+1}}),
            )?;
            let found = locations(&result, uri, &rows, &group.name, false)?;
            if !matches_original(&found, point, bound) {
                return Err("LSP_CALLBACK_DEFINITION");
            }
            checked += 1;
        }
        let result = client.request(
            "textDocument/references",
            json!({"textDocument":{"uri":uri},
                "position":{"line":point.line,"character":point.start},
                "context":{"includeDeclaration":false}}),
        )?;
        let found = locations(&result, uri, &rows, &group.name, true)?;
        if !found
            .into_iter()
            .eq(group.references.iter().map(|&s| offset_span(s, offset)))
        {
            return Err("LSP_CALLBACK_REFERENCES");
        }
    }
    Ok(checked)
}

fn matches_original(found: &[Span], point: Span, bound: bool) -> bool {
    if bound {
        found == [point]
    } else {
        found.is_empty()
    }
}

#[test]
fn moving_a_literal_preserves_columns_and_negative_answers() {
    let original = Span {
        line: 9,
        start: 4,
        end: 11,
    };
    let moved = offset_span(original, 1);
    assert_eq!(
        moved,
        Span {
            line: 10,
            ..original
        }
    );
    assert!(matches_original(&[moved], moved, true));
    assert!(matches_original(&[], moved, false));
    assert!(!matches_original(&[original], moved, true));
    assert!(!matches_original(&[moved, moved], moved, true));
    assert!(!matches_original(&[moved], moved, false));
    assert!(!matches_original(&[], moved, true));
}

pub fn check(
    client: &mut Client,
    uri: &str,
    source: &str,
    symbols: &Symbols,
    change: &Change,
    callbacks: &[CallbackSet],
) -> Result<[usize; 2]> {
    let mut edited = symbols.clone();
    for (name, pos) in &change.added {
        if edited.insert(name.clone(), vec![*pos]).is_some() {
            return Err("OVERWRITE");
        }
    }
    change_document(client, uri, 2, &change.source, &edited)?;
    change_document(client, uri, 3, source, symbols)?;

    // An appended declaration never moves a call. In a separate edit, move
    // all symbols, then require both directions of navigation to move too.
    let moved = super::sample::shifted(source);
    let mut shifted = symbols.clone();
    for span in shifted.values_mut().flatten() {
        *span = offset_span(*span, 1);
    }
    change_document(client, uri, 4, &moved, &shifted)?;
    let shifted_count = check_callbacks(client, uri, &moved, 1, callbacks)?;
    change_document(client, uri, 5, source, symbols)?;
    let restored_count = check_callbacks(client, uri, source, 0, callbacks)?;
    Ok([shifted_count, restored_count])
}

#[test]
fn one_literal_per_name_and_correct_line_after_trailing_cr() {
    let change = append("A\r", &["тест".into(), "тест".into()]).unwrap();
    assert_eq!(change.added.len(), 1);
    assert_eq!(
        change.added["тест"],
        Span {
            line: 2,
            start: 10,
            end: 14
        }
    );
    assert_eq!(lines(&change.source)[2], "Процедура тест()");
    for bad in ["", "a.b", "имя\n", "x()", "2f"] {
        assert!(append("", &[bad.to_owned()]).is_err());
    }
}
