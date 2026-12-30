use super::super::{access, apply, directory, pinned, tests::Case, Locked, Result};
use super::handle;
use rentgen_posting_core::history::{History, Operation, MAX_COMMANDS};
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const UID: u32 = 23005;
const AMOUNT: i64 = 107_500;

fn issue() -> Operation {
    serde_json::from_str(include_str!("../../../fixtures/issue.json")).unwrap()
}

fn posted() -> Case {
    let case = Case::create();
    assert_eq!(apply(&case.store(), issue()).unwrap().step.status, "OK");
    case
}

fn policy(dir: &Path, revision: &str, members: Value) {
    let input = json!({"warehouse":"SKLAD-01","members":members});
    access::replace(dir, OsStr::new(revision), input.to_string().as_bytes()).unwrap();
}

fn grant(milli: i64) -> Value {
    json!([{"uid":UID,"role":"quantity","document":"RN-001","document_revision":1,
        "line":3,"new_milli":milli}])
}

fn edit(id: &str, milli: i64) -> Value {
    json!({"action":"quantity","request_id":id,"document":"RN-001","expected_revision":1,
        "line":3,"new_milli":milli})
}

fn reply() -> Value {
    json!({"schema":"rentgen.expense.quantity/1","document":"RN-001","revision":3,
        "posted":true,"line":3,"new_milli":107500})
}

fn send(dir: &Path, request: &Value) -> Result<Value> {
    let anchor = directory(dir).unwrap();
    handle(&pinned(&anchor), UID, request.to_string().as_bytes())
}

fn history(dir: &Path) -> History {
    Locked::open(dir).unwrap().load().unwrap()
}

fn files(dir: &Path) -> [(u64, Vec<u8>); 2] {
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
    ["history.json", "access.json"].map(|name| {
        let path = dir.join(name);
        (fs::metadata(&path).unwrap().ino(), fs::read(path).unwrap())
    })
}

#[track_caller]
fn unchanged(dir: &Path, request: &Value, expected: Result<Value>) {
    let before = files(dir);
    assert_eq!(send(dir, request), expected);
    assert_eq!(files(dir), before);
}

#[test]
fn quantity_replaces_only_the_third_line_of_the_successful_post() {
    let case = posted();
    let dir = case.store();
    // This later, rejected post still has posted=true and revision=1.
    let mut rejected = issue();
    rejected.request_id = "REJECTED".into();
    rejected.command.expected_revision = 1;
    rejected.command.lines.truncate(1);
    assert_eq!(apply(&dir, rejected).unwrap().step.status, "ALREADY_POSTED");
    policy(&dir, "0", grant(AMOUNT));
    let before = history(&dir);
    let access = files(&dir)[1].clone();
    let request = edit("EDIT", AMOUNT);
    assert_eq!(send(&dir, &request), Ok(reply()));
    assert_eq!(files(&dir)[1], access);
    let after = history(&dir);
    assert_eq!(after.schema, "rentgen.expense.history/3");
    assert_eq!(after.entries.len(), 4);
    assert_eq!(&after.entries[..2], before.entries.as_slice());
    assert_eq!(after.entries[2].request_id, "Q23005:EDIT-C");
    assert_eq!(after.entries[3].request_id, "Q23005:EDIT-P");
    assert_eq!(
        json!(after.entries[2].command),
        json!({"op":"cancel","document":"RN-001","expected_revision":1,"lines":[]})
    );
    assert_eq!(
        json!(after.entries[3].command),
        json!({"op":"post","document":"RN-001","expected_revision":2,"lines":[
            {"sku":"SOCKET","milli":4000},{"sku":"CABLE","milli":7500},
            {"sku":"CABLE","milli":107500}]})
    );
    let steps = after.report().unwrap().trace.steps;
    assert_eq!(steps[2].balances, before.initial.opening);
    let mut expected = before.initial.opening;
    expected[0].milli = 5_000;
    expected[1].milli = 36_000;
    assert_eq!(steps[3].balances, expected);
    unchanged(&dir, &edit("OTHER", AMOUNT), Err("STALE_REVISION"));

    // The receipt remains historical even if the owner later cancels revision 3.
    let mut cancel = after.entries[2].clone();
    cancel.request_id = "LATER".into();
    cancel.command.expected_revision = 3;
    assert_eq!(apply(&dir, cancel).unwrap().step.status, "OK");
    unchanged(&dir, &request, Ok(reply()));
    policy(&dir, "1", json!([]));
    unchanged(&dir, &request, Err("ACCESS_DENIED"));
    policy(&dir, "2", grant(AMOUNT));
    unchanged(&dir, &request, Ok(reply()));
    policy(&dir, "3", grant(AMOUNT - 1));
    unchanged(&dir, &request, Err("ACCESS_DENIED"));
    unchanged(&dir, &edit("EDIT", AMOUNT - 1), Err("REQUEST_CONFLICT"));
}

#[test]
fn quantity_requires_the_whole_grant_and_never_accepts_a_replacement_body() {
    let case = posted();
    let dir = case.store();
    policy(&dir, "0", grant(AMOUNT));
    for (field, value) in [
        ("line", json!(2)), // same SKU
        ("line", json!(4)),
        ("new_milli", json!(107501)),
        ("document", json!("RN-002")),
        ("expected_revision", json!(3)),
    ] {
        let mut request = edit("EDIT", AMOUNT);
        request[field] = value;
        unchanged(&dir, &request, Err("ACCESS_DENIED"));
    }
    let mut injected = edit("EDIT", AMOUNT);
    injected["lines"] = json!(issue().command.lines);
    unchanged(&dir, &injected, Err("INVALID_REQUEST"));
    for other in [
        json!({"action":"apply","operation":issue()}),
        json!({"action":"cancel","request_id":"EDIT","document":"RN-001","expected_revision":1}),
        json!({"action":"print","document":"RN-001"}),
        json!({"action":"report"}),
        json!({"action":"attest"}),
        json!({"action":"query","request":"{}"}),
        json!({"action":"correct","request_id":"EDIT","base_sha256":"0".repeat(64),
            "change":{"warehouse":"SKLAD-01","document":"RN-001","expected_revision":1,
                "lines":issue().command.lines}}),
    ] {
        unchanged(&dir, &other, Err("ACCESS_DENIED"));
    }
}

#[test]
fn failed_second_post_leaves_the_original_active_and_the_request_id_free() {
    let case = posted();
    let dir = case.store();
    // 113500 alone fits, but the untouched earlier CABLE line adds 7500.
    policy(&dir, "0", grant(113_500));
    unchanged(&dir, &edit("EDIT", 113_500), Err("INSUFFICIENT_STOCK"));
    policy(&dir, "1", grant(AMOUNT));
    assert_eq!(send(&dir, &edit("EDIT", AMOUNT)), Ok(reply()));
}

#[test]
fn changing_roles_cannot_reinterpret_a_peer_id_or_expand_a_quantity_receipt() {
    for quantity_first in [false, true] {
        for pair in [false, true] {
            let case = posted();
            let dir = case.store();
            let ordinary = if pair {
                // Exactly the same replacement. Only the operation family differs.
                let mut lines = issue().command.lines;
                lines[2].milli = AMOUNT;
                let base = crate::journal::digest(&crate::journal::snapshot(&dir).unwrap());
                json!({"action":"correct","request_id":"EDIT","base_sha256":base,
                    "change":{"warehouse":"SKLAD-01","document":"RN-001","expected_revision":1,
                        "lines":lines}})
            } else {
                let mut other = issue();
                other.command.document = "RN-002".into();
                other.command.lines.truncate(1);
                other.request_id = "EDIT".into();
                json!({"action":"apply","operation":other})
            };
            let post = json!([{"uid":UID,"role":"post"}]);
            let quantity = edit("EDIT", AMOUNT);
            let (first, second, original, switched) = if quantity_first {
                (quantity, ordinary, grant(AMOUNT), post)
            } else {
                (ordinary, quantity, post, grant(AMOUNT))
            };
            policy(&dir, "0", original.clone());
            let receipt = send(&dir, &first).unwrap();
            if quantity_first {
                assert_eq!(receipt, reply());
            } else {
                assert_eq!(receipt["request_id"], "U23005:EDIT");
            }
            policy(&dir, "1", switched);
            unchanged(&dir, &first, Err("ACCESS_DENIED"));
            unchanged(&dir, &second, Err("REQUEST_CONFLICT"));
            // A distinct ID can still post the other document in either order.
            if !pair {
                if quantity_first {
                    let mut fresh = second;
                    fresh["operation"]["request_id"] = json!("FRESH");
                    assert_eq!(send(&dir, &fresh).unwrap()["step"]["status"], "OK");
                } else {
                    assert_eq!(send(&dir, &edit("FRESH", AMOUNT)), Ok(reply()));
                }
                assert_eq!(history(&dir).schema, "rentgen.expense.history/3");
            }
            policy(&dir, "2", original);
            unchanged(&dir, &first, Ok(receipt));
        }
    }
}

#[test]
fn quantity_needs_two_free_slots_but_retry_needs_none() {
    for count in [MAX_COMMANDS - 2, MAX_COMMANDS - 1, MAX_COMMANDS] {
        let case = posted();
        let dir = case.store();
        policy(&dir, "0", grant(AMOUNT));
        {
            let lock = Locked::open(&dir).unwrap();
            let mut history = lock.load().unwrap();
            let mut op = issue();
            op.command.lines.truncate(1);
            op.command.lines[0].milli = 1;
            for i in 1..count {
                op.request_id = format!("FILL-{i}");
                op.command.document = format!("OTHER-{i}");
                let (receipt, appended) = history.apply(op.clone()).unwrap();
                assert!(appended && receipt.step.status == "OK");
            }
            lock.write(&history).unwrap();
        }
        let request = edit("EDIT", AMOUNT);
        if count == MAX_COMMANDS - 2 {
            assert_eq!(send(&dir, &request), Ok(reply()));
            assert_eq!(history(&dir).entries.len(), MAX_COMMANDS);
            unchanged(&dir, &request, Ok(reply()));
        } else {
            unchanged(&dir, &request, Err("SERVICE_UNAVAILABLE"));
        }
    }
}
