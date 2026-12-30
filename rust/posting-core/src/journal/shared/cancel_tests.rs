use super::super::tests::Case;
use super::*;
use rentgen_posting_core::{history::MAX_COMMANDS, model::Scenario};
use serde_json::json;
use std::fs;
use std::os::unix::fs::MetadataExt;

const PEER: u32 = 23004;

fn policy(dir: &Path, previous: &str, revision: Option<u32>) {
    let mut members = vec![
        json!({"uid":23001,"role":"read"}),
        json!({"uid":23002,"role":"post"}),
        json!({"uid":23003,"role":"print","document":"RN-001"}),
    ];
    if let Some(revision) = revision {
        members.push(json!({"uid":PEER,"role":"cancel","document":"RN-001",
            "document_revision":revision}));
    }
    let input = json!({"warehouse":"SKLAD-01","members":members});
    access::replace(dir, OsStr::new(previous), input.to_string().as_bytes()).unwrap();
}

fn steps(dir: &Path, numbers: &[usize]) {
    let scenario: Scenario =
        serde_json::from_str(include_str!("../../../fixtures/expense.json")).unwrap();
    for &number in numbers {
        let op = Operation {
            warehouse: scenario.warehouse.clone(),
            request_id: format!("STEP-{number}"),
            command: scenario.commands[number - 1].clone(),
        };
        let receipt = crate::journal::apply(dir, op).unwrap();
        let expected = if number == 3 { "ALREADY_POSTED" } else { "OK" };
        assert_eq!(receipt.step.status, expected);
    }
}

fn undo(id: &str, document: &str, revision: u32) -> Value {
    json!({"action":"cancel","request_id":id,"document":document,"expected_revision":revision})
}

fn reply(revision: u32) -> Value {
    json!({"schema":"rentgen.expense.cancellation/1","document":"RN-001",
        "revision":revision,"posted":false})
}

fn send(root: &Path, uid: u32, request: &Value) -> Result<Value> {
    handle(root, uid, request.to_string().as_bytes())
}

fn snapshot(root: &Path) -> (u64, Vec<u8>) {
    let path = root.join("history.json");
    (fs::metadata(&path).unwrap().ino(), fs::read(path).unwrap())
}

#[test]
fn retry_returns_the_original_cancellation_without_reversing_a_repost() {
    let case = Case::create();
    let dir = case.store();
    let file = directory(&dir).unwrap();
    let root = pinned(&file);
    steps(&dir, &[1]);
    policy(&dir, "0", Some(1));
    let first = undo("UNDO-1", "RN-001", 1);
    let fresh = undo("UNDO-2", "RN-001", 1);
    assert_eq!(send(&root, PEER, &first), Ok(reply(2)));
    let history = Locked::open(&dir).unwrap().load().unwrap();
    assert_eq!(history.entries.len(), 2);
    assert_eq!(history.entries[1].request_id, "U23004:UNDO-1");
    let report = history.report().unwrap();
    let step = &report.trace.steps[1];
    assert_eq!(step.balances, history.initial.opening);
    assert_eq!(
        json!(step.movements),
        json!([{"sku":"CABLE","delta_milli":12500},{"sku":"SOCKET","delta_milli":4000}])
    );

    // Another document is posted, then RN-001 is posted with different lines.
    for additions in [&[][..], &[7][..], &[9][..]] {
        steps(&dir, additions);
        let before = snapshot(&root);
        assert_eq!(send(&root, PEER, &first), Ok(reply(2)));
        assert_eq!(send(&root, PEER, &fresh), Err("STALE_REVISION"));
        assert_eq!(snapshot(&root), before);
    }
    let next = undo("UNDO-2", "RN-001", 3);
    let before = snapshot(&root);
    assert_eq!(send(&root, PEER, &next), Err("ACCESS_DENIED"));
    policy(&dir, "1", Some(3));
    assert_eq!(send(&root, PEER, &first), Err("ACCESS_DENIED"));
    let reused = undo("UNDO-1", "RN-001", 3);
    assert_eq!(send(&root, PEER, &reused), Err("REQUEST_CONFLICT"));
    assert_eq!(snapshot(&root), before);
    // The stale attempts did not reserve UNDO-2.
    assert_eq!(send(&root, PEER, &next), Ok(reply(4)));
    let before = snapshot(&root);
    policy(&dir, "2", None);
    assert_eq!(send(&root, PEER, &next), Err("ACCESS_DENIED"));
    assert_eq!(snapshot(&root), before);
}

#[test]
fn unrelated_posts_and_rejected_reposts_are_absent_from_the_reply() {
    let cancel = |numbers: &[usize]| {
        let case = Case::create();
        let dir = case.store();
        steps(&dir, numbers);
        policy(&dir, "0", Some(1));
        let file = directory(&dir).unwrap();
        send(&pinned(&file), PEER, &undo("UNDO-1", "RN-001", 1)).unwrap()
    };
    let original = cancel(&[1]);
    assert_eq!(original, reply(2));
    assert_eq!(cancel(&[7, 1, 3]), original);
}

#[test]
fn cancellation_is_a_separate_action_for_one_peer_document_and_revision() {
    let case = Case::create();
    let dir = case.store();
    let file = directory(&dir).unwrap();
    let root = pinned(&file);
    steps(&dir, &[1, 7]);
    policy(&dir, "0", Some(1));
    let before = snapshot(&root);
    let request = undo("UNDO-1", "RN-001", 1);
    for uid in [23001, 23002, 23003, 23005] {
        assert_eq!(send(&root, uid, &request), Err("ACCESS_DENIED"));
    }
    let query = json!({"schema":"rentgen.expense.query/1","after":0,"through":2,
        "text":"ВЫБРАТЬ Товар ИЗ Обороты","parameters":{}});
    let operation = json!({"warehouse":"SKLAD-01","request_id":"UNDO-1",
        "command":{"op":"cancel","document":"RN-001","expected_revision":1,"lines":[]}});
    for denied in [
        undo("UNDO-1", "RN-002", 1),
        undo("UNDO-1", "RN-404", 1),
        undo("UNDO-1", "RN-001", 3),
        json!({"action":"print","document":"RN-001"}),
        json!({"action":"report"}),
        json!({"action":"attest"}),
        json!({"action":"query","request":query.to_string()}),
        json!({"action":"apply","operation":operation}),
        json!({"action":"correct","request_id":"FIX","base_sha256":"0".repeat(64),
            "change":{"warehouse":"SKLAD-01","document":"RN-001","expected_revision":1,
                "lines":[{"sku":"CABLE","milli":50}]}}),
    ] {
        assert_eq!(send(&root, PEER, &denied), Err("ACCESS_DENIED"));
    }
    for (field, value) in [
        ("uid", json!(23002)),
        ("warehouse", json!("SKLAD-01")),
        ("lines", json!([])),
        ("document_revision", json!(1)),
    ] {
        let mut extra = request.clone();
        extra[field] = value;
        assert_eq!(send(&root, PEER, &extra), Err("INVALID_REQUEST"));
    }
    let duplicate = br#"{"action":"cancel","request_id":"UNDO-1","document":"RN-001",
        "expected_revision":3,"expected_revision":1}"#;
    assert_eq!(handle(&root, PEER, duplicate), Err("INVALID_REQUEST"));
    assert_eq!(snapshot(&root), before);
}

#[test]
fn a_full_history_permits_exact_retry_but_does_not_disclose_capacity() {
    for count in [MAX_COMMANDS - 1, MAX_COMMANDS] {
        let case = Case::create();
        let dir = case.store();
        steps(&dir, &[1]);
        policy(&dir, "0", Some(1));
        let lock = Locked::open(&dir).unwrap();
        let mut history = lock.load().unwrap();
        let mut op = history.entries[0].clone();
        op.command.lines.truncate(1);
        op.command.lines[0].milli = 1;
        for i in 1..count {
            op.request_id = format!("FILL-{i}");
            op.command.document = format!("OTHER-{i}");
            let (receipt, appended) = history.apply(op.clone()).unwrap();
            assert!(appended && receipt.step.status == "OK");
        }
        lock.write(&history).unwrap();
        let wire = undo("UNDO-1", "RN-001", 1).to_string();
        let cancel = |history| serve_locked(&lock, history, PEER, wire.as_bytes());
        let expected = if count < MAX_COMMANDS {
            assert_eq!(cancel(history), Ok(reply(2)));
            Ok(reply(2))
        } else {
            Err("SERVICE_UNAVAILABLE")
        };
        let before = snapshot(&dir);
        let full = lock.load().unwrap();
        assert_eq!(full.entries.len(), MAX_COMMANDS);
        assert_eq!(cancel(full), expected);
        assert_eq!(snapshot(&dir), before);
    }
}
