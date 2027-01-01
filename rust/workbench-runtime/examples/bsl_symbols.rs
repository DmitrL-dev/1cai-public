//! Compare the Rust index on the fixed public form sample with a separate
//! BSL Language Server. No source text, URIs or symbol names in the report.
#![forbid(unsafe_code)]
#[path = "support/corpus.rs"]
mod corpus;
#[path = "bsl_symbols/cross.rs"]
mod cross;
#[path = "bsl_symbols/edits.rs"]
mod edits;
#[path = "bsl_symbols/positions.rs"]
mod positions;
#[path = "bsl_symbols/protocol.rs"]
mod protocol;
#[path = "bsl_symbols/receivers.rs"]
mod receivers;
#[path = "bsl_symbols/sample.rs"]
mod sample;

use positions::{lines, literal, local, locations, table, CallbackKind, Span};
use protocol::{Client, Result};
use rentgen_workbench_runtime::{digest, semantic::hex};
use sample::{Case, JAR, ROWS, SNAPSHOT};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    time::Instant,
};

fn file_uri(path: &Path) -> Result<String> {
    use std::fmt::Write;
    let text = path.to_str().ok_or("URI")?;
    if !text.starts_with('/') {
        return Err("UNIX_ONLY");
    }
    let mut uri = String::from("file://");
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'.' | b'~') {
            uri.push(b as char);
        } else {
            write!(uri, "%{b:02X}").unwrap();
        }
    }
    Ok(uri)
}
#[derive(Default, Serialize)]
struct CallbackCounts {
    literals: usize,
    both: usize,
    neither: usize,
    one_way: usize,
}
// Diagnostic counts only. Keep the versioned LSP control and digest unchanged.
#[derive(Default, Serialize)]
struct CallbackBindings {
    candidate: usize,
    not_exported: usize,
    candidate_without_lsp: usize,
}
#[derive(Default, Serialize)]
struct Counts {
    receivers: BTreeMap<CallbackKind, CallbackCounts>,
    modules: usize,
    events: usize,
    distinct_names_by_module: usize,
    events_without_symbol: usize,
    missing_callback_references: usize,
    declarations: usize,
    server_symbols: usize,
    exact_declarations: usize,
    local_calls: usize,
    exact_definitions: usize,
    reference_queries: usize,
    callbacks: usize,
    callback_definitions: usize,
    callback_references: usize,
    matched_references: usize,
    extra_references: usize,
    missing_references: usize,
}
struct Audit {
    counts: Counts,
    callback_bindings: BTreeMap<CallbackKind, CallbackBindings>,
    receipts: Vec<Value>,
    symbol_requests: usize,
    symbol_us: u128,
    initialized_us: u128,
    first_us: u128,
    navigation_us: u128,
    edit_us: u128,
    callback_checks: [usize; 2],
}
impl Audit {
    fn compare(
        &mut self,
        client: &mut Client,
        uri: &str,
        case: &Case,
        repeat: bool,
        change: Option<&edits::Change>,
    ) -> Result<()> {
        let document = json!({"uri":uri});
        let source = case.source.strip_prefix('\u{feff}').unwrap_or(&case.source);
        let rows = lines(source);
        client.notify(
            "textDocument/didOpen",
            json!({"textDocument":{"uri":uri,"languageId":"bsl","version":1,"text":source}}),
        )?;
        let start = Instant::now();
        let mut observed = None;
        for _ in 0..if repeat { case.events.len() } else { 1 } {
            let result = client.request(
                "textDocument/documentSymbol",
                json!({"textDocument":document}),
            )?;
            let next = table(&result, &rows)?;
            if observed.is_none() {
                self.first_us += start.elapsed().as_micros();
            }
            if observed.as_ref().is_some_and(|v| *v != next) {
                return Err("UNSTABLE_SYMBOLS");
            }
            observed = Some(next);
            self.symbol_requests += 1;
        }
        self.symbol_us += start.elapsed().as_micros();
        let symbols = observed.ok_or("NO_SYMBOLS")?;
        let count = &mut self.counts;
        count.modules += 1;
        count.events += case.events.len();
        count.distinct_names_by_module += case.events.iter().collect::<BTreeSet<_>>().len();
        count.events_without_symbol += case
            .events
            .iter()
            .filter(|name| !symbols.contains_key(name.as_str()))
            .count();
        count.declarations += case.declarations.len();
        count.server_symbols += symbols.values().map(Vec::len).sum::<usize>();
        let nav_start = Instant::now();
        let mut targets = vec![];
        let mut callback_sets = Vec::new();
        for (name, line) in &case.declarations {
            let known = symbols.get(name).map(Vec::as_slice).unwrap_or_default();
            if let [only] = known {
                if only.line + 1 == *line {
                    count.exact_declarations += 1;
                }
            }
            let calls = case.calls.get(name).map(Vec::as_slice).unwrap_or_default();
            let callbacks = case
                .callbacks
                .get(name)
                .map(Vec::as_slice)
                .unwrap_or_default();
            if calls.is_empty() && callbacks.is_empty() {
                continue;
            }
            count.callbacks += callbacks.len();
            count.local_calls += calls.len();
            let [point] = known else { continue };
            let mut sites = Vec::new();
            let mut bindings = Vec::new();
            for &pos in calls {
                let site = local(&rows, pos, name)?;
                let result = client.request(
                    "textDocument/definition",
                    json!({"textDocument":document,
                    "position":{"line":site.line,"character":site.start}}),
                )?;
                let found = locations(&result, uri, &rows, name, false)?;
                if found.as_slice() == [*point] && point.line + 1 == *line {
                    count.exact_definitions += 1;
                }
                sites.push(site);
                bindings.push((site, found));
            }
            let mut literals = BTreeSet::new();
            let mut evidence = vec![];
            for callback in callbacks {
                let (site, kind) = literal(&rows, callback.position, name, callback.idle)?;
                let result = client.request(
                    "textDocument/definition",
                    json!({"textDocument":document,
                    "position":{"line":site.line,"character":site.start+1}}),
                )?;
                let found = locations(&result, uri, &rows, name, false)?;
                let same = found.as_slice() == [*point] && point.line + 1 == *line;
                if same {
                    count.callback_definitions += 1;
                } else if !found.is_empty() {
                    return Err("DIFFERENT_CALLBACK");
                }
                evidence.push((site, kind, same));
                if !literals.insert(site) {
                    return Err("DUPLICATE_CALLBACK");
                }
                bindings.push((site, found));
            }
            let refs=client.request("textDocument/references",json!({"textDocument":document,
                "position":{"line":point.line,"character":point.start},"context":{"includeDeclaration":false}}))?;
            count.reference_queries += 1;
            let found = locations(&refs, uri, &rows, name, true)?;
            let expected = sites.iter().copied().collect::<BTreeSet<Span>>();
            let actual = found.iter().copied().collect::<BTreeSet<Span>>();
            if expected.len() != sites.len() || actual.len() != found.len() {
                return Err("DUPLICATE_POSITION");
            }
            for ((site, kind, definition), callback) in evidence.iter().zip(callbacks) {
                let detail = count.receivers.entry(*kind).or_default();
                detail.literals += 1;
                let reference = actual.contains(site);
                match (*definition, reference) {
                    (true, true) => detail.both += 1,
                    (false, false) => detail.neither += 1,
                    _ => detail.one_way += 1,
                }
                let core = self.callback_bindings.entry(*kind).or_default();
                if callback.candidate {
                    core.candidate += 1;
                    core.candidate_without_lsp += usize::from(!*definition && !reference);
                } else {
                    core.not_exported += 1;
                }
            }
            count.matched_references += expected.intersection(&actual).count();
            count.callback_references += literals.intersection(&actual).count();
            count.missing_references += expected.difference(&actual).count();
            count.missing_callback_references += literals.difference(&actual).count();
            let expected = expected.union(&literals).copied().collect::<BTreeSet<_>>();
            count.extra_references += actual.difference(&expected).count();
            if change.is_some() && !evidence.is_empty() {
                callback_sets.push(edits::CallbackSet {
                    name: name.clone(),
                    declaration: *point,
                    definitions: evidence
                        .iter()
                        .map(|&(site, _, same)| (site, same))
                        .collect(),
                    references: found.clone(),
                });
            }
            targets.push(json!([name, bindings, found, evidence]));
        }
        self.navigation_us += nav_start.elapsed().as_micros();
        if let Some(change) = change {
            let edit_start = Instant::now();
            let verified = edits::check(client, uri, source, &symbols, change, &callback_sets)?;
            for (total, checked) in self.callback_checks.iter_mut().zip(verified) {
                *total += checked;
            }
            self.edit_us += edit_start.elapsed().as_micros();
        }
        self.receipts.push(json!([
            case.sha,
            case.events,
            case.declarations,
            symbols,
            targets
        ]));
        client.notify("textDocument/didClose", json!({"textDocument":document}))?;
        Ok(())
    }
}

fn initialize(client: &mut Client, root: &str) -> Result<()> {
    let init=client.request("initialize",json!({"processId":std::process::id(),"rootUri":root,
        "capabilities":{"general":{"positionEncodings":["utf-16"]},"textDocument":{"documentSymbol":{"hierarchicalDocumentSymbolSupport":true}}}}))?;
    if init["serverInfo"]["name"] != "BSL Language Server"
        || init["serverInfo"]["version"] != "1.0.5"
        || init["capabilities"]["positionEncoding"] != "utf-16"
    {
        return Err("LSP_VERSION");
    }
    client.notify("initialized", json!({}))?;
    Ok(())
}

fn measure(
    client: &mut Client,
    cases: Vec<Case>,
    root: &str,
    repeat: bool,
    start: Instant,
    changes: Option<Vec<edits::Change>>,
) -> Result<Audit> {
    initialize(client, root)?;
    let mut audit = Audit {
        counts: Counts::default(),
        callback_bindings: BTreeMap::new(),
        receipts: vec![],
        symbol_requests: 0,
        symbol_us: 0,
        initialized_us: start.elapsed().as_micros(),
        first_us: 0,
        navigation_us: 0,
        edit_us: 0,
        callback_checks: [0; 2],
    };
    for (i, case) in cases.into_iter().enumerate() {
        audit.compare(
            client,
            &format!("{root}/Form{i}.bsl"),
            &case,
            repeat,
            changes.as_ref().map(|v| &v[i]),
        )?;
    }
    client.request("shutdown", Value::Null)?;
    client.notify("exit", Value::Null)?;
    Ok(audit)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    if let [java, jar, work, flag] = args.as_slice() {
        if flag == Path::new("--receivers") {
            return receivers::run(java, jar, work);
        }
        let exercise = match flag.to_str() {
            Some("--common") => Some(cross::Exercise::Links),
            Some("--closed") => Some(cross::Exercise::Close),
            Some("--reopen") => Some(cross::Exercise::Reopen),
            _ => None,
        };
        if let Some(exercise) = exercise {
            return cross::run(java, jar, work, exercise);
        }
    }
    let (args, tier1) = match args.as_slice() {
        [args @ .., flag] if flag == Path::new("--tier1") => (args, true),
        args => (args, false),
    };
    let [java, jar, work, root, source, mode] = args else {
        return Err(
            "JAVA JAR EMPTY_WORK_PATH DATA HANDLER_ROWS per-event|per-module|edit-revert [--tier1] or JAVA JAR EMPTY_WORK_PATH --receivers|--common|--closed|--reopen",
        );
    };
    let repeat = match mode.to_str() {
        Some("per-event") => true,
        Some("per-module" | "edit-revert") => false,
        _ => return Err("MODE"),
    };
    if !java.is_absolute() || !java.is_file() || !jar.is_absolute() {
        return Err("RUNTIME");
    }
    sample::check_jar(jar)?;
    let (cases, mut runtime) = sample::load(root, source)?;
    fs::create_dir(work).map_err(|_| "WORK_EXISTS")?;
    let work = work.canonicalize().map_err(|_| "WORK")?;
    let prepare = Instant::now();
    let changes = if mode.to_str() == Some("edit-revert") {
        sample::check_buffers(&mut runtime, &cases)?;
        let cache = work.join(".index");
        fs::create_dir(&cache).map_err(|_| "CACHE")?;
        Some(edits::prepare(root, &cache, &cases)?)
    } else {
        None
    };
    let prepare_us = prepare.elapsed().as_micros();
    drop(runtime);
    let uri = file_uri(&work)?;
    for (i, case) in cases.iter().enumerate() {
        fs::write(work.join(format!("Form{i}.bsl")), &case.source).map_err(|_| "STAGE")?;
    }
    let start = Instant::now();
    let audit = protocol::run(java, jar, &work, tier1, move |client| {
        measure(client, cases, &uri, repeat, start, changes)
    })?;
    let elapsed_us = start.elapsed().as_micros();
    let comparison = hex(digest(
        &serde_json::to_vec(&audit.receipts).map_err(|_| "SERDE")?,
    ));
    let mut report = json!({
        "schema":1,"scope":"bsl-lsp-local-calls-v1","snapshot":SNAPSHOT,
        "event_rows":ROWS, "jar_sha256":JAR, "counts":audit.counts,
        "comparison_sha256":comparison, "local_modules_only":true,
        "native_executed":false,"write_allowed":false
    });
    verify(&report, audit.symbol_requests, repeat)?;
    report["requests"] = json!(audit.symbol_requests);
    report["mode"] = json!(mode);
    report["tier1"] = json!(tier1);
    report["server_us"] = json!(elapsed_us);
    report["symbols_us"] = json!(audit.symbol_us);
    report["initialized_us"] = json!(audit.initialized_us);
    report["first_symbols_us"] = json!(audit.first_us);
    report["navigation_us"] = json!(audit.navigation_us);
    if mode.to_str() == Some("edit-revert") {
        if audit.edit_us == 0 {
            return Err("EDIT_MISSING");
        }
        if audit.callback_checks != [audit.counts.callbacks; 2] {
            return Err("INCOMPLETE_CALLBACKS");
        }
        report["edit_revert"] = json!({"index_us":prepare_us,"change_us":audit.edit_us,
            "callback_bindings":audit.callback_bindings,"shifted_callbacks":audit.callback_checks[0],
            "restored_callbacks":audit.callback_checks[1],
            "rechecked_modules":audit.counts.modules,"added":audit.counts.distinct_names_by_module,
            "restored_events":audit.counts.events,"all_events":5104,"in_memory":true});
    }
    println!("{report}");
    Ok(())
}

// Compare the complete position digest and all the counters. A missing
// symbol is meaningful only with the positive controls on the same files.
const CONTROL: &str = include_str!("bsl_symbols/expected.json");
fn verify(report: &Value, requests: usize, repeat: bool) -> Result<()> {
    let expected: Value = serde_json::from_str(CONTROL).map_err(|_| "CONTROL")?;
    if report != &expected || requests != if repeat { 82 } else { 14 } {
        return Err("COMPARISON_DRIFT");
    }
    Ok(())
}

#[test]
fn a_digest_change_or_one_missing_control_prevents_acceptance() {
    let expected: Value = serde_json::from_str(CONTROL).unwrap();
    assert_eq!(verify(&expected, 14, false), Ok(()));
    assert_eq!(verify(&expected, 82, true), Ok(()));
    assert!(verify(&expected, 82, false).is_err());
    for field in [
        "exact_declarations",
        "events_without_symbol",
        "matched_references",
        "callback_definitions",
        "missing_callback_references",
    ] {
        let mut changed = expected.clone();
        changed["counts"][field] = Value::Null;
        assert!(verify(&changed, 14, false).is_err());
    }
    let mut changed = expected.clone();
    changed["comparison_sha256"] = json!("0".repeat(64));
    assert!(verify(&changed, 14, false).is_err());
    assert!(verify(&json!({}), 14, false).is_err());
}

#[test]
fn file_uri_preserves_path_boundaries() {
    assert_eq!(
        file_uri(Path::new("/ru/я %#1")).unwrap(),
        "file:///ru/%D1%8F%20%25%231"
    );
    assert_eq!(file_uri(Path::new("not/absolute")), Err("UNIX_ONLY"));
}
