//! Bridge between a credentialled local peer and one pinned private journal.
//! Peer identity comes only from the kernel. Policy checks and any publication
//! use one directory lock. Revocation applies to retries as well as new work.
use super::{
    access, apply_locked, channel, correction, directory, pinned, History, Locked, Operation,
    RequestScope, Result, CORRUPT, MAX_OPERATION, UNSAFE,
};
use rentgen_posting_core::{application, correction::Correction, ledger::valid_code};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Report {},
    Attest {},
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
    // A correction reserves the two suffixes. A peer's local request ID
    // cannot also identify an unrelated single-command publication.
    if !valid_code(id) || (pair && id.len() > 30) || id.ends_with("-C") || id.ends_with("-P") {
        return Err("INVALID_REQUEST_ID");
    }
    let key = scope.key(id)?;
    let conflict = if pair {
        history.entries.iter().any(|entry| entry.request_id == key)
    } else {
        let cancel = format!("{key}-C");
        let post = format!("{key}-P");
        history
            .entries
            .iter()
            .any(|entry| entry.request_id == cancel || entry.request_id == post)
    };
    if conflict {
        return Err("REQUEST_CONFLICT");
    }
    Ok(())
}

fn serve_locked(lock: &Locked, history: History, uid: u32, raw: &[u8]) -> Result<Value> {
    let warehouse = &history.initial.warehouse;
    access::authorize(lock, warehouse, uid, false)?;
    let request = parse(raw)?;
    if matches!(&request, Request::Apply { .. } | Request::Correct { .. }) {
        access::authorize(lock, warehouse, uid, true)?;
    }
    let scope = RequestScope::Peer(uid);
    let output = match request {
        Request::Report {} => serde_json::to_value(history.report()?),
        Request::Attest {} => {
            let scenario = history.report()?.scenario;
            let bytes = serde_json::to_vec(&scenario).map_err(|_| CORRUPT)?;
            serde_json::to_value(application::attest(&bytes)?)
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
    fn callers_cannot_choose_a_peer_a_path_or_an_administrative_action() {
        for request in [
            r#"{"action":"report","uid":23001}"#,
            r#"{"action":"report","action":"report"}"#,
            r#"{"action":"report","path":"elsewhere"}"#,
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
