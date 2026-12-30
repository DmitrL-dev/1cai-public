//! Bridge between a credentialled local peer and one pinned private journal.
//! Peer identity comes only from the kernel. Policy checks and any publication
//! use one directory lock. Revocation applies to retries as well as new work.
use super::{
    access, apply_locked, channel, correction, directory, pinned, History, Locked, Operation,
    RequestScope, Result, CORRUPT, MAX_OPERATION, UNSAFE,
};
use rentgen_posting_core::{
    application,
    correction::Correction,
    ledger::valid_code,
    model::{Command, Line, Report},
    print_form, query,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

mod quantity;

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Report {},
    Attest {},
    Print {
        document: String,
    },
    Cancel {
        request_id: String,
        document: String,
        expected_revision: u32,
    },
    Quantity {
        request_id: String,
        document: String,
        expected_revision: u32,
        line: usize,
        new_milli: i64,
    },
    Query {
        // Give the query decoder the original JSON, including duplicate
        // members and exact number tokens that a Value could normalize.
        request: String,
    },
    Apply {
        operation: Operation,
    },
    Correct {
        request_id: String,
        base_sha256: String,
        change: Correction,
    },
}

fn parse(raw: &[u8]) -> Result<Request> {
    const INVALID: &str = "INVALID_REQUEST";
    if raw.len() > MAX_OPERATION {
        return Err(INVALID);
    }
    let request: Request = serde_json::from_slice(raw).map_err(|_| INVALID)?;
    let value: Value = serde_json::from_slice(raw).map_err(|_| INVALID)?;
    if serde_json::to_value(&request).map_err(|_| INVALID)? != value {
        return Err(INVALID);
    }
    Ok(request)
}

fn check_id(history: &History, scope: RequestScope, id: &str, pair: bool) -> Result<()> {
    // A local ID belongs to one action family for the lifetime of this UID's
    // history, even if its current grant differs from the original one.
    if !valid_code(id) || (pair && id.len() > 30) || id.ends_with("-C") || id.ends_with("-P") {
        return Err("INVALID_REQUEST_ID");
    }
    let key = scope.key(id)?;
    let other = match scope {
        RequestScope::Peer(uid) if id.len() <= 30 => Some(RequestScope::Quantity(uid).key(id)?),
        RequestScope::Quantity(uid) => Some(RequestScope::Peer(uid).key(id)?),
        _ => None,
    };
    if history.entries.iter().any(|entry| {
        let stored = entry.request_id.as_str();
        let paired = stored
            .strip_suffix("-C")
            .or_else(|| stored.strip_suffix("-P"));
        let root = paired.unwrap_or(stored);
        (root == key.as_str() && paired.is_some() != pair) || Some(root) == other.as_deref()
    }) {
        return Err("REQUEST_CONFLICT");
    }
    Ok(())
}

fn scenario_bytes(history: &History) -> Result<Vec<u8>> {
    serde_json::to_vec(&history.report()?.scenario).map_err(|_| CORRUPT)
}

// The owner's print form also identifies its position and the entire history.
// Only this projection may cross a document-scoped grant.
#[derive(Serialize)]
struct Document {
    schema: &'static str,
    warehouse: String,
    document: String,
    revision: u32,
    lines: Vec<Line>,
    totals: Vec<Line>,
}

fn active_form(report: &Report, document: &str) -> Result<print_form::PrintForm> {
    // A rejected repost can have posted=true. Find the last successful
    // transition first, then require that it wasn't a cancellation.
    let (index, posted) = report
        .trace
        .steps
        .iter()
        .enumerate()
        .rfind(|(_, step)| step.document == document && step.status == "OK")
        .filter(|(_, step)| step.posted)
        .ok_or("NOT_POSTED")?;
    let bytes = serde_json::to_vec(&report.scenario).map_err(|_| CORRUPT)?;
    let form = print_form::issue(&bytes, index + 1).map_err(|_| CORRUPT)?;
    if form.warehouse != report.scenario.warehouse
        || form.document != document
        || form.revision != posted.revision
    {
        return Err(CORRUPT);
    }
    Ok(form)
}

fn print_document(history: &History, document: &str) -> Result<Document> {
    let form = active_form(&history.report()?, document)?;
    Ok(Document {
        schema: "rentgen.expense.document/1",
        warehouse: form.warehouse,
        document: form.document,
        revision: form.revision,
        lines: form.lines,
        totals: form.totals,
    })
}

#[derive(Serialize)]
struct Cancellation {
    schema: &'static str,
    document: String,
    revision: u32,
    posted: bool,
}

fn cancel_document(
    lock: &Locked,
    mut history: History,
    scope: RequestScope,
    request_id: String,
    document: String,
    expected_revision: u32,
) -> Result<Cancellation> {
    check_id(&history, scope, &request_id, false)?;
    let operation = Operation {
        warehouse: history.initial.warehouse.clone(),
        request_id,
        command: Command {
            op: "cancel".into(),
            document: document.clone(),
            expected_revision,
            lines: Vec::new(),
        },
    };
    // apply_scoped also stages business rejections in memory. Drop those
    // with this private copy so they consume neither a slot nor a request ID.
    let (receipt, appended) = history
        .apply_scoped(scope, operation)
        .map_err(|e| match e {
            "HISTORY_FULL" => "SERVICE_UNAVAILABLE",
            _ => e,
        })?;
    let step = receipt.step;
    if step.status != "OK" {
        return Err("STALE_REVISION");
    }
    if step.document != document
        || step.op != "cancel"
        || step.posted
        || expected_revision.checked_add(1) != Some(step.revision)
    {
        return Err(CORRUPT);
    }
    if appended {
        lock.write(&history)?;
    } else {
        // An earlier successful rename may have lost its acknowledgement.
        lock.durable()?;
    }
    Ok(Cancellation {
        schema: "rentgen.expense.cancellation/1",
        document,
        revision: step.revision,
        posted: false,
    })
}

fn serve_locked(lock: &Locked, history: History, uid: u32, raw: &[u8]) -> Result<Value> {
    let warehouse = &history.initial.warehouse;
    access::authorize_member(lock, warehouse, uid)?;
    let request = parse(raw)?;
    match &request {
        Request::Print { document } => access::authorize_print(lock, warehouse, uid, document)?,
        Request::Cancel {
            document,
            expected_revision,
            ..
        } => access::authorize_cancel(lock, warehouse, uid, document, *expected_revision)?,
        Request::Quantity {
            document,
            expected_revision,
            line,
            new_milli,
            ..
        } => access::authorize_quantity(
            lock,
            warehouse,
            uid,
            document,
            *expected_revision,
            *line,
            *new_milli,
        )?,
        Request::Report {} | Request::Attest {} | Request::Query { .. } => {
            access::authorize(lock, warehouse, uid, false)?
        }
        Request::Apply { .. } | Request::Correct { .. } => {
            access::authorize(lock, warehouse, uid, true)?
        }
    }
    let scope = RequestScope::Peer(uid);
    let output = match request {
        Request::Report {} => serde_json::to_value(history.report()?),
        Request::Print { document } => serde_json::to_value(print_document(&history, &document)?),
        Request::Cancel {
            request_id,
            document,
            expected_revision,
        } => serde_json::to_value(cancel_document(
            lock,
            history,
            scope,
            request_id,
            document,
            expected_revision,
        )?),
        Request::Quantity {
            request_id,
            document,
            expected_revision,
            line,
            new_milli,
        } => serde_json::to_value(quantity::apply(
            lock,
            history,
            uid,
            request_id,
            document,
            expected_revision,
            line,
            new_milli,
        )?),
        Request::Attest {} => {
            let bytes = scenario_bytes(&history)?;
            serde_json::to_value(application::attest(&bytes)?)
        }
        Request::Query { request } => {
            let bytes = scenario_bytes(&history)?;
            serde_json::to_value(query::execute(&bytes, request.as_bytes())?)
        }
        Request::Apply { operation } => {
            check_id(&history, scope, &operation.request_id, false)?;
            serde_json::to_value(apply_locked(lock, history, scope, operation)?)
        }
        Request::Correct {
            request_id,
            base_sha256,
            change,
        } => {
            check_id(&history, scope, &request_id, true)?;
            let receipt = correction::apply_locked(
                lock,
                history,
                scope,
                OsStr::new(&request_id),
                OsStr::new(&base_sha256),
                &change,
            )?;
            serde_json::to_value(receipt)
        }
    };
    output.map_err(|_| "COMMIT_UNKNOWN")
}

// `anchor` is always the /proc/self/fd entry of a directory opened by serve,
// never client input. Open "." through that anchor for a fresh lock owner per
// request. A dup would keep the flock alive until the listener shuts down.
fn reopen(anchor: &Path) -> Result<Locked> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(anchor.join("."))
        .map_err(|_| UNSAFE)?;
    Locked::acquire(file)
}

pub(super) fn handle(anchor: &Path, uid: u32, raw: &[u8]) -> Result<Value> {
    let lock = reopen(anchor)?;
    let history = lock.load().map_err(|_| "ACCESS_DENIED")?;
    serve_locked(&lock, history, uid, raw)
}

pub(super) fn serve(dir: &Path, path: &Path, count: &OsStr) -> Result<()> {
    let file: File = directory(dir)?;
    let anchor = pinned(&file);
    {
        let lock = reopen(&anchor)?;
        let warehouse = lock.load()?.report()?.scenario.warehouse;
        access::inspect_locked(&lock, &warehouse)?;
    }
    channel::serve(&anchor, path, count)
}

#[cfg(test)]
mod cancel_tests;

#[cfg(test)]
mod quantity_tests;

#[cfg(test)]
mod tests {
    use super::super::tests::Case;
    use super::*;
    use serde_json::json;

    fn policy(dir: &Path, revision: &str, role: Option<&str>) {
        let members: Vec<Value> = role
            .into_iter()
            .map(|role| json!({"uid":23001,"role":role}))
            .collect();
        let policy = json!({"warehouse":"SKLAD-01","members":members});
        access::replace(dir, OsStr::new(revision), policy.to_string().as_bytes()).unwrap();
    }

    fn print_grants(dir: &Path) {
        let grants = json!({"warehouse":"SKLAD-01","members":[
            {"uid":23001,"role":"read"}, {"uid":23002,"role":"post"},
            {"uid":23003,"role":"print","document":"RN-001"}
        ]});
        access::replace(dir, OsStr::new("0"), grants.to_string().as_bytes()).unwrap();
    }

    fn print(root: &Path, uid: u32, document: &str) -> Result<Value> {
        let request = json!({"action":"print","document":document});
        handle(root, uid, request.to_string().as_bytes())
    }

    #[test]
    fn print_projects_only_the_active_post_even_after_rejected_reposts() {
        use rentgen_posting_core::model::Scenario;
        use std::fs;
        use std::os::unix::fs::MetadataExt;

        let case = Case::create();
        let dir = case.store();
        let file = directory(&dir).unwrap();
        let root = pinned(&file);
        print_grants(&dir);
        assert_eq!(print(&root, 23003, "RN-001"), Err("NOT_POSTED"));
        assert_eq!(print(&root, 23003, "RN-002"), Err("ACCESS_DENIED"));
        let first = json!({
            "schema":"rentgen.expense.document/1","warehouse":"SKLAD-01","document":"RN-001",
            "revision":1,"lines":[{"sku":"SOCKET","milli":4000},{"sku":"CABLE","milli":7500},
                {"sku":"CABLE","milli":5000}],
            "totals":[{"sku":"CABLE","milli":12500},{"sku":"SOCKET","milli":4000}]
        });
        let replacement = json!({
            "schema":"rentgen.expense.document/1","warehouse":"SKLAD-01","document":"RN-001",
            "revision":3,"lines":[{"sku":"SOCKET","milli":6000},{"sku":"CABLE","milli":2500}],
            "totals":[{"sku":"CABLE","milli":2500},{"sku":"SOCKET","milli":6000}]
        });
        let scenario: Scenario =
            serde_json::from_str(include_str!("../../fixtures/expense.json")).unwrap();
        assert_eq!(scenario.commands.len(), 10);
        let path = dir.join("history.json");
        for (index, command) in scenario.commands.into_iter().enumerate() {
            let step = index + 1;
            let op = Operation {
                warehouse: scenario.warehouse.clone(),
                request_id: format!("STEP-{step}"),
                command,
            };
            crate::journal::apply(&dir, op).unwrap();
            let before = fs::read(&path).unwrap();
            let inode = fs::metadata(&path).unwrap().ino();
            // Steps 2 and 3 are rejected, 8 cancels, 9 reposts. Changes to
            // RN-002 must never alter even a single field in the RN-001 reply.
            let expected = match step {
                1..=7 => Ok(first.clone()),
                8 => Err("NOT_POSTED"),
                9..=10 => Ok(replacement.clone()),
                _ => unreachable!(),
            };
            for uid in [23001, 23002, 23003] {
                assert_eq!(print(&root, uid, "RN-001"), expected);
            }
            assert_eq!(print(&root, 23003, "RN-002"), Err("ACCESS_DENIED"));
            let other = print(&root, 23001, "RN-002");
            if (7..=9).contains(&step) {
                assert_eq!(other.unwrap()["document"], "RN-002");
            } else {
                assert_eq!(other, Err("NOT_POSTED"));
            }
            assert_eq!(fs::metadata(&path).unwrap().ino(), inode);
            assert_eq!(fs::read(&path).unwrap(), before);
        }
        let changed = json!({"warehouse":"SKLAD-01","members":[
            {"uid":23003,"role":"print","document":"RN-002"}
        ]});
        access::replace(&dir, OsStr::new("1"), changed.to_string().as_bytes()).unwrap();
        assert_eq!(print(&root, 23003, "RN-001"), Err("ACCESS_DENIED"));
        assert_eq!(print(&root, 23003, "RN-002"), Err("NOT_POSTED"));
        policy(&dir, "2", None);
        assert_eq!(print(&root, 23003, "RN-002"), Err("ACCESS_DENIED"));
    }

    #[test]
    fn print_grants_cannot_probe_other_documents_or_use_warehouse_actions() {
        let case = Case::create();
        let dir = case.store();
        let file = directory(&dir).unwrap();
        let root = pinned(&file);
        print_grants(&dir);
        for uid in [23001, 23002, 23003] {
            for document in ["", "rn-001", "../RN-001", "RN-001 "] {
                assert_eq!(print(&root, uid, document), Err("ACCESS_DENIED"));
            }
        }
        let issue: Value = serde_json::from_str(include_str!("../../fixtures/issue.json")).unwrap();
        for request in [
            json!({"action":"report"}),
            json!({"action":"attest"}),
            json!({"action":"query","request":"bad query"}),
            json!({"action":"apply","operation":issue}),
            json!({"action":"correct","request_id":"FIX","base_sha256":"bad hash",
                "change":{"warehouse":"SKLAD-01","document":"RN-001","expected_revision":1,
                    "lines":[{"sku":"CABLE","milli":50}]}}),
        ] {
            let wire = request.to_string();
            assert_eq!(handle(&root, 23003, wire.as_bytes()), Err("ACCESS_DENIED"));
        }
        for raw in [
            r#"{"action":"print"}"#,
            r#"{"action":"print","document":1}"#,
            r#"{"action":"print","document":"RN-001","document":"RN-002"}"#,
            r#"{"action":"print","document":"RN-001","step":1}"#,
            r#"{"action":"print","document":"RN-001","uid":23002}"#,
        ] {
            assert_eq!(handle(&root, 23003, raw.as_bytes()), Err("INVALID_REQUEST"));
            assert_eq!(handle(&root, 23004, raw.as_bytes()), Err("ACCESS_DENIED"));
        }
        // A replay error would expose an unauthorized lookup.
        let lock = Locked::open(&dir).unwrap();
        let mut broken = lock.load().unwrap();
        assert!(broken.entries.is_empty());
        broken.schema.clear();
        assert_eq!(broken.report(), Err(CORRUPT));
        let raw = br#"{"action":"print","document":"RN-002"}"#;
        assert_eq!(
            serve_locked(&lock, broken, 23003, raw),
            Err("ACCESS_DENIED")
        );
    }

    #[test]
    fn lock_ends_after_each_request_and_retries_require_fresh_access() {
        let case = Case::create();
        let dir = case.store();
        let file = directory(&dir).unwrap();
        let root = pinned(&file);
        let op: Operation =
            serde_json::from_str(include_str!("../../fixtures/issue.json")).unwrap();
        let body = json!({"action":"apply","operation":op}).to_string();
        let apply = || handle(&root, 23001, body.as_bytes());
        assert_eq!(apply(), Err("ACCESS_DENIED"));
        policy(&dir, "0", Some("post"));
        let first = apply().unwrap();
        assert_eq!(first["request_id"], "U23001:STEP-1");
        assert_eq!(first["position"], 1);
        policy(&dir, "1", None);
        assert_eq!(apply(), Err("ACCESS_DENIED"));
        assert_eq!(handle(&root, 23001, b"bad"), Err("ACCESS_DENIED"));
        policy(&dir, "2", Some("read"));
        assert_eq!(apply(), Err("ACCESS_DENIED"));
        let report = handle(&root, 23001, br#"{"action":"report"}"#).unwrap();
        assert_eq!(report["trace"]["steps"], json!([first["step"]]));
        policy(&dir, "3", Some("post"));
        assert_eq!(apply(), Ok(first));
        assert_eq!(handle(&root, 23002, body.as_bytes()), Err("ACCESS_DENIED"));
        assert_eq!(Locked::open(&dir).unwrap().load().unwrap().entries.len(), 1);
    }

    #[test]
    fn query_envelope_preserves_inner_tokens_and_counts_towards_the_wire_limit() {
        let raw = r#"{"after":1.00e+0,"after":9007199254740993}"#;
        let mut wire = serde_json::to_vec(&json!({"action":"query","request":raw})).unwrap();
        wire.resize(MAX_OPERATION, b' ');
        let Ok(Request::Query { request }) = parse(&wire) else {
            panic!("Expected a query envelope");
        };
        assert_eq!(request, raw);
        wire.push(b' ');
        assert!(matches!(parse(&wire), Err("INVALID_REQUEST")));
    }

    #[test]
    fn query_reads_only_the_authorized_projection_and_never_writes_history() {
        use std::fs;
        use std::os::unix::fs::MetadataExt;

        let case = Case::create();
        let dir = case.store();
        let file = directory(&dir).unwrap();
        let root = pinned(&file);
        let issue = serde_json::from_str(include_str!("../../fixtures/issue.json")).unwrap();
        crate::journal::apply(&dir, issue).unwrap();
        let grants = json!({"warehouse":"SKLAD-01","members":[
            {"uid":23001,"role":"read"}, {"uid":23002,"role":"post"}
        ]});
        access::replace(&dir, OsStr::new("0"), grants.to_string().as_bytes()).unwrap();
        let history = dir.join("history.json");
        let original = fs::read(&history).unwrap();
        let inode = fs::metadata(&history).unwrap().ino();
        let raw = r#"{"schema":"rentgen.expense.query/1","after":0,"through":1,
            "text":"ВЫБРАТЬ Расход ИЗ Обороты ГДЕ Товар = &Товар","parameters":{"Товар":"CABLE"}}"#;
        let run = |uid, request: &str| {
            let body = json!({"action":"query","request":request});
            handle(&root, uid, body.to_string().as_bytes())
        };
        let expected = json!({
            "schema":"rentgen.expense.rows/1","warehouse":"SKLAD-01",
            "table":"Обороты","after":0,"through":1,
            "columns":[{"name":"Расход","kind":"milli"}],"rows":[[12500]]
        });
        for uid in [23001, 23002] {
            assert_eq!(run(uid, raw).unwrap(), expected);
        }
        let syntax = raw.replace("Расход", "*");
        assert_eq!(run(23001, &syntax), Err("INVALID_QUERY_SYNTAX"));
        let duplicate = raw.replacen('{', r#"{"after":0,"#, 1);
        assert_eq!(run(23001, &duplicate), Err("INVALID_QUERY"));
        policy(&dir, "1", None);
        for request in [raw, &syntax, &duplicate] {
            assert_eq!(run(23001, request), Err("ACCESS_DENIED"));
        }
        assert_eq!(fs::metadata(&history).unwrap().ino(), inode);
        assert_eq!(fs::read(&history).unwrap(), original);
    }

    #[test]
    fn callers_cannot_choose_a_peer_a_path_or_an_administrative_action() {
        for request in [
            r#"{"action":"report","uid":23001}"#,
            r#"{"action":"report","action":"report"}"#,
            r#"{"action":"report","path":"elsewhere"}"#,
            r#"{"action":"query","request":"{}","path":"elsewhere"}"#,
            r#"{"action":"query","request":"{}","request":"{}"}"#,
            r#"{"action":"query","request":{}}"#,
            r#"{"action":"access","members":[]}"#,
            r#"{"action":"backup"}"#,
            r#"{"action":"apply","operation":["A","B",["cancel","D",1,[]]]}"#,
        ] {
            assert!(parse(request.as_bytes()).is_err());
        }
        let case = Case::create();
        let mut history = Locked::open(&case.store()).unwrap().load().unwrap();
        let scope = RequestScope::Peer(23001);
        for id in ["X-C", "X-P", "U23002:X", ""] {
            assert_eq!(
                check_id(&history, scope, id, false),
                Err("INVALID_REQUEST_ID")
            );
        }
        assert!(check_id(&history, scope, &"X".repeat(30), true).is_ok());
        assert!(check_id(&history, scope, &"X".repeat(31), true).is_err());
        let mut op: Operation =
            serde_json::from_str(include_str!("../../fixtures/issue.json")).unwrap();
        history.apply_scoped(scope, op.clone()).unwrap();
        assert_eq!(
            check_id(&history, scope, "STEP-1", true),
            Err("REQUEST_CONFLICT")
        );
        assert!(check_id(&history, RequestScope::Peer(23002), "STEP-1", true).is_ok());
        op.request_id = "FIX-C".into();
        history.apply_scoped(scope, op).unwrap();
        assert_eq!(
            check_id(&history, scope, "FIX", false),
            Err("REQUEST_CONFLICT")
        );
    }
}
