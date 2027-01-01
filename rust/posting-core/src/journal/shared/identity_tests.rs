//! Cross-node retries use the same logical IDs, with new kernel UIDs and new rights.
use super::super::{access, backup, digest, tests::Case, Result};
use super::quantity_tests::{edit, files, history, issue, policy, reply, send_as};
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

const POST: u32 = 23001;
const EDIT: u32 = 23002;
const A: u32 = 24001;
const B: u32 = 24002;

fn post() -> Value {
    json!({"action":"apply","operation":issue()})
}
fn roles(writer: u32, editor: u32) -> Value {
    json!([{"uid":writer,"role":"post"},{"uid":editor,"role":"quantity","document":"RN-001",
    "document_revision":1,"line":3,"new_milli":107500}])
}
fn initial_post(dir: &Path, request: &Value) -> Value {
    // A quantity grant must name a successful posting, not a future revision.
    let early = json!({"warehouse":"SKLAD-01","members":roles(POST, EDIT)});
    let before = history(dir);
    assert_eq!(
        access::replace(dir, OsStr::new("0"), early.to_string().as_bytes()),
        Err("INVALID_ACCESS")
    );
    assert_eq!(access::inspect(dir), Err("NO_ACCESS_POLICY"));
    assert_eq!(history(dir), before);
    policy(dir, "0", json!([{"uid":POST,"role":"post"}]));
    let result = send_as(dir, POST, request).unwrap();
    assert_eq!(result["step"]["status"], "OK");
    policy(dir, "1", roles(POST, EDIT));
    result
}

fn users(a: u32, b: u32) -> Value {
    // Deliberately reversed input. Stored policy is canonical.
    json!([{"uid":b,"history_uid":EDIT},{"uid":a,"history_uid":POST}])
}
fn mapping(pin: &str, accounts: Value) -> Value {
    json!({"warehouse":"SKLAD-01","backup_sha256":pin,"users":accounts})
}
fn bind(dir: &Path, input: &Value) -> Result<Value> {
    access::identities::bind(dir, input.to_string().as_bytes())
        .map(|s| serde_json::to_value(s).unwrap())
}

fn restored(dir: &Path, label: &str) -> (PathBuf, String) {
    let path = dir.with_file_name(format!("{label}.json"));
    let target = dir.with_file_name(label);
    backup::create(dir, &path).unwrap();
    let bytes = fs::read(&path).unwrap();
    let pin = digest(&bytes);
    backup::restore(&target, &path, OsStr::new(&pin)).unwrap();
    assert_eq!(access::inspect(&target), Err("NO_ACCESS_POLICY"));
    assert_eq!(history(dir), history(&target));
    assert_eq!(fs::read(path).unwrap(), bytes);
    (target, pin)
}

#[test]
fn one_post_then_one_quantity_pair_survive_two_moves_and_uid_reuse() {
    let case = Case::create();
    let origin = case.store();
    let request = post();
    let receipt = initial_post(&origin, &request);
    assert_eq!(receipt["request_id"], "U23001:STEP-1");
    assert_eq!(receipt["step"]["status"], "OK");
    let (dir, pin) = restored(&origin, "first");
    let input = mapping(&pin, users(A, B));
    let first = bind(&dir, &input).unwrap();
    assert_eq!(
        first,
        json!({"schema":"rentgen.expense.access/2","warehouse":"SKLAD-01",
 "revision":1,"members":[],"identities":{"history_schema":"rentgen.expense.history/2","entries":1,
 "backup_sha256":pin,"users":[{"uid":A,"history_uid":POST},{"uid":B,"history_uid":EDIT}]}})
    );
    let saved = files(&dir);
    let mut retry = input.clone();
    retry["users"].as_array_mut().unwrap().reverse();
    assert_eq!(bind(&dir, &retry), Ok(first));
    assert_eq!(bind(&dir, &mapping(&pin, users(B, A))), Err("STALE_ACCESS"));
    for uid in [POST, EDIT, A, B] {
        assert_eq!(send_as(&dir, uid, &request), Err("ACCESS_DENIED"));
    }
    assert_eq!(files(&dir), saved);
    assert_eq!(
        access::replace(
            &dir,
            OsStr::new("1"),
            br#"{"warehouse":"SKLAD-01","members":[{"uid":23001,"role":"post"}]}"#
        ),
        Err("INVALID_ACCESS")
    );
    policy(&dir, "1", roles(A, B));
    assert_eq!(bind(&dir, &input), Err("STALE_ACCESS"));
    let before = files(&dir);
    assert_eq!(send_as(&dir, A, &request), Ok(receipt.clone()));
    assert_eq!(send_as(&dir, POST, &request), Err("ACCESS_DENIED"));
    assert_eq!(send_as(&dir, B, &request), Err("ACCESS_DENIED"));
    assert_eq!(files(&dir), before);

    // The same local ID is free for the other actor. Adding the pair upgrades
    // history /2 to /3 without changing the backup or its /2 prefix pin.
    let change = edit("STEP-1", 107500);
    assert_eq!(send_as(&dir, B, &change), Ok(reply()));
    let after = history(&dir);
    assert_eq!(after.schema, "rentgen.expense.history/3");
    assert_eq!(
        after
            .entries
            .iter()
            .map(|e| e.request_id.as_str())
            .collect::<Vec<_>>(),
        ["U23001:STEP-1", "Q23002:STEP-1-C", "Q23002:STEP-1-P"]
    );
    assert_eq!(files(&dir)[1], before[1]);
    let frozen = files(&dir);
    assert_eq!(send_as(&dir, B, &change), Ok(reply()));
    assert_eq!(send_as(&dir, A, &request), Ok(receipt.clone()));
    assert_eq!(files(&dir), frozen);

    let (next, pin2) = restored(&dir, "second");
    let inventory = serde_json::to_value(access::identities::inventory(&next).unwrap()).unwrap();
    assert_eq!(
        inventory,
        json!({
            "schema":"rentgen.expense.history-users/1","warehouse":"SKLAD-01","backup_sha256":pin2,
            "history_schema":"rentgen.expense.history/3","entries":3,"owner_entries":0,
            "users":[{"history_uid":POST,"entries":1},{"history_uid":EDIT,"entries":2}]
        })
    );
    let input2 = mapping(&pin2, users(EDIT, POST));
    bind(&next, &input2).unwrap();
    policy(&next, "1", roles(EDIT, POST));
    let kept = files(&next);
    assert_eq!(send_as(&next, EDIT, &request), Ok(receipt));
    assert_eq!(send_as(&next, POST, &change), Ok(reply()));
    assert_eq!(send_as(&next, POST, &request), Err("ACCESS_DENIED"));
    assert_eq!(send_as(&next, EDIT, &change), Err("ACCESS_DENIED"));
    assert_eq!(files(&next), kept);
    policy(&next, "2", json!([]));
    assert_eq!(send_as(&next, POST, &change), Err("ACCESS_DENIED"));
    let mut altered = roles(EDIT, POST);
    altered[1]["new_milli"] = json!(107499);
    policy(&next, "3", altered);
    assert_eq!(
        send_as(&next, POST, &edit("STEP-1", 107499)),
        Err("REQUEST_CONFLICT")
    );
    policy(&next, "4", roles(EDIT, POST));
    assert_eq!(send_as(&next, POST, &change), Ok(reply()));
    assert_eq!(files(&next)[0], kept[0]);
    assert_eq!(backup::fingerprint(&history(&next)).unwrap(), pin2);
    assert_eq!(digest(&fs::read(dir.with_extension("json")).unwrap()), pin);
}

#[test]
fn bad_or_incomplete_bindings_publish_nothing() {
    let case = Case::create();
    let origin = case.store();
    initial_post(&origin, &post());
    send_as(&origin, EDIT, &edit("ADJUST", 107500)).unwrap();
    let (dir, pin) = restored(&origin, "copy");
    let input = mapping(&pin, users(A, B));
    let bytes = fs::read(dir.join("history.json")).unwrap();
    for bad in [
        json!([]),
        json!([{"uid":A,"history_uid":POST}]),
        json!([{"uid":B,"history_uid":EDIT}]),
        users(A, A),
        json!([{"uid":A,"history_uid":POST},{"uid":B,"history_uid":POST}]),
        users(0, B),
        users(65534, B),
        users(A, 2147483648),
        json!([[A, POST], [B, EDIT]]),
        json!(null),
        json!([{"uid":A,"history_uid":POST,"role":"post"}]),
        json!((1..=65)
            .map(|n| json!({"uid":n,"history_uid":23000+n}))
            .collect::<Vec<_>>()),
    ] {
        assert_eq!(bind(&dir, &mapping(&pin, bad)), Err("INVALID_IDENTITIES"));
    }
    let duplicate = input
        .to_string()
        .replacen("\"uid\":", "\"uid\":24002,\"uid\":", 1);
    assert_eq!(
        access::identities::bind(&dir, duplicate.as_bytes()),
        Err("INVALID_IDENTITIES")
    );
    let mut other = input.clone();
    other["warehouse"] = json!("OTHER");
    assert_eq!(bind(&dir, &other), Err("WAREHOUSE_MISMATCH"));
    assert_eq!(
        bind(&dir, &mapping(&"x".repeat(64), users(A, B))),
        Err("INVALID_IDENTITIES")
    );
    assert_eq!(
        bind(&dir, &mapping(&"0".repeat(64), users(A, B))),
        Err("BACKUP_MISMATCH")
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    assert_eq!(fs::read(dir.join("history.json")).unwrap(), bytes);
    assert_eq!(bind(&origin, &input), Err("STALE_ACCESS"));
    bind(&dir, &input).unwrap();
    policy(&dir, "1", roles(A, B));
    assert_eq!(send_as(&dir, B, &edit("ADJUST", 107500)), Ok(reply()));
}

#[test]
fn another_valid_journal_with_the_same_roles_cannot_use_a_foreign_policy() {
    let case = Case::create();
    let source = case.store();
    initial_post(&source, &post());
    let (dir, pin) = restored(&source, "one");
    bind(&dir, &mapping(&pin, users(A, B))).unwrap();
    policy(&dir, "1", roles(A, B));
    let other = Case::create();
    let mut request = post();
    request["operation"]["request_id"] = json!("OTHER");
    initial_post(&other.store(), &request);
    let live = dir.join("history.json");
    let swapped = fs::read(other.store().join("history.json")).unwrap();
    fs::write(&live, &swapped).unwrap();
    assert_eq!(history(&dir), history(&other.store()));
    assert_eq!(access::inspect(&dir), Err("CORRUPT_ACCESS"));
    assert_eq!(send_as(&dir, A, &post()), Err("ACCESS_DENIED"));
    assert_eq!(
        access::replace(
            &dir,
            OsStr::new("2"),
            br#"{"warehouse":"SKLAD-01","members":[]}"#
        ),
        Err("CORRUPT_ACCESS")
    );
    assert_eq!(fs::read(live).unwrap(), swapped);
}
