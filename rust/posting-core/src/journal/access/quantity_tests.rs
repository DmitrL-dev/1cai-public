use super::tests::{append_steps, assert_record, REVOKE, WAREHOUSE};
use super::*;
use crate::journal::tests::Case;
use serde_json::{json, Value};

fn target() -> Value {
    json!({"uid":50,"role":"quantity","document":"RN-001",
        "document_revision":1,"line":2,"new_milli":5000})
}

fn policy(members: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"warehouse":WAREHOUSE,"members":members})).unwrap()
}

#[test]
fn only_the_granted_peer_and_exact_change_are_authorized() {
    let case = Case::create();
    let dir = case.store();
    append_steps(&dir, 7);
    let input = policy(json!([
        target(),
        {"uid":10,"role":"read"},
        {"uid":20,"role":"post"},
        {"uid":30,"role":"print","document":"RN-001"},
        {"uid":40,"role":"cancel","document":"RN-001","document_revision":1}
    ]));
    let granted = replace(&dir, OsStr::new("0"), &input).unwrap();
    assert_eq!(inspect(&dir), Ok(granted));
    assert_record(
        &dir,
        concat!(
            r#"{"schema":"rentgen.expense.access/1","warehouse":"SKLAD-01","revision":1,"#,
            r#""members":[{"uid":10,"role":"read"},{"uid":20,"role":"post"},"#,
            r#"{"uid":30,"role":"print","document":"RN-001"},"#,
            r#"{"uid":40,"role":"cancel","document":"RN-001","document_revision":1},"#,
            r#"{"uid":50,"role":"quantity","document":"RN-001","document_revision":1,"#,
            r#""line":2,"new_milli":5000}]}"#
        ),
    );
    {
        let lock = Locked::open(&dir).unwrap();
        let check = |uid, document, revision, line, milli| {
            as_peer(&lock, WAREHOUSE, uid)
                .and_then(|p| p.authorize_quantity(document, revision, line, milli))
        };
        assert_eq!(as_peer(&lock, WAREHOUSE, 50).map(|p| p.history_uid), Ok(50));
        assert_eq!(check(50, "RN-001", 1, 2, 5000), Ok(()));
        for uid in [0, 10, 20, 30, 40, 51] {
            assert_eq!(check(uid, "RN-001", 1, 2, 5000), Err(DENIED));
        }
        assert_eq!(check(50, "RN-002", 1, 2, 5000), Err(DENIED));
        assert_eq!(check(50, "RN-001", 3, 2, 5000), Err(DENIED));
        assert_eq!(check(50, "RN-001", 1, 3, 5000), Err(DENIED));
        assert_eq!(check(50, "RN-001", 1, 2, 5001), Err(DENIED));
        assert_eq!(
            as_peer(&lock, "OTHER", 50).and_then(|p| p.authorize_quantity("RN-001", 1, 2, 5000)),
            Err(DENIED)
        );
        for write in [false, true] {
            assert_eq!(
                as_peer(&lock, WAREHOUSE, 50).and_then(|p| p.authorize(write)),
                Err(DENIED)
            );
        }
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 50).and_then(|p| p.authorize_print("RN-001")),
            Err(DENIED)
        );
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 50).and_then(|p| p.authorize_cancel("RN-001", 1)),
            Err(DENIED)
        );
    }
    replace(&dir, OsStr::new("1"), REVOKE).unwrap();
    let lock = Locked::open(&dir).unwrap();
    assert_eq!(
        as_peer(&lock, WAREHOUSE, 50).and_then(|p| p.authorize_quantity("RN-001", 1, 2, 5000)),
        Err(DENIED)
    );
}

#[test]
fn a_grant_requires_a_real_change_to_the_original_posted_line() {
    let case = Case::create();
    let dir = case.store();
    let input = policy(json!([target()]));
    assert_eq!(replace(&dir, OsStr::new("0"), &input), Err(INVALID));
    assert_eq!(inspect(&dir), Err("NO_ACCESS_POLICY"));
    // Lines 2 and 3 both contain CABLE. Their quantities are 7500 and 5000.
    // Rejected reposts and the cancellation at step 8 do not replace step 1.
    append_steps(&dir, 8);
    replace(&dir, OsStr::new("0"), &input).unwrap();
    let state = |name: &str| {
        let path = dir.join(name);
        (fs::metadata(&path).unwrap().ino(), fs::read(path).unwrap())
    };
    let before = (state(NAME), state("history.json"));
    for (revision, line, new_milli) in [
        (1, 1, 4000),
        (1, 2, 7500),
        (1, 3, 5000),
        (1, 4, 5000),
        (2, 2, 5000),
        (3, 2, 5000),
    ] {
        let mixed = policy(
            json!([target(), {"uid":51,"role":"quantity","document":"RN-001",
            "document_revision":revision,"line":line,"new_milli":new_milli}]),
        );
        assert_eq!(replace(&dir, OsStr::new("1"), &mixed), Err(INVALID));
        assert_eq!((state(NAME), state("history.json")), before);
    }
}

#[test]
fn restored_grants_use_the_named_revision_even_after_a_repost() {
    let case = Case::create();
    let dir = case.store();
    append_steps(&dir, 9);
    let file = dir.with_file_name("copy.json");
    let restored = dir.with_file_name("restored");
    backup::create(&dir, &file).unwrap();
    let pin = digest(&fs::read(&file).unwrap());
    backup::restore(&restored, &file, OsStr::new(&pin)).unwrap();
    // Revision 3 has only two lines. The third line of revision 1 can
    // still be granted for an exact retry after restoring the journal.
    let mut grant = target();
    grant["line"] = json!(3);
    grant["new_milli"] = json!(6000);
    grant["document_revision"] = json!(3);
    let input = policy(json!([&grant]));
    assert_eq!(replace(&restored, OsStr::new("0"), &input), Err(INVALID));
    grant["document_revision"] = json!(1);
    let input = policy(json!([grant]));
    replace(&restored, OsStr::new("0"), &input).unwrap();
    let lock = Locked::open(&restored).unwrap();
    assert_eq!(
        as_peer(&lock, WAREHOUSE, 50).and_then(|p| p.authorize_quantity("RN-001", 1, 3, 6000)),
        Ok(())
    );
    assert_eq!(
        as_peer(&lock, WAREHOUSE, 50).and_then(|p| p.authorize_quantity("RN-001", 3, 3, 6000)),
        Err(DENIED)
    );
}

#[test]
fn quantity_fields_are_strictly_typed_and_exclusive_to_this_role() {
    let valid = |member: &Value| parse(&policy(json!([member]))).is_ok();
    assert!(!valid(&json!([50, "quantity", "RN-001", 1, 2, 5000])));
    for field in ["document", "document_revision", "line", "new_milli"] {
        let mut grant = target();
        assert!(grant.as_object_mut().unwrap().remove(field).is_some());
        assert!(!valid(&grant));
        grant[field] = Value::Null;
        assert!(!valid(&grant));
    }
    for mut other in [
        json!({"uid":1,"role":"read"}),
        json!({"uid":1,"role":"post"}),
        json!({"uid":1,"role":"print","document":"RN-001"}),
        json!({"uid":1,"role":"cancel","document":"RN-001","document_revision":1}),
    ] {
        assert!(valid(&other));
        for field in ["line", "new_milli"] {
            other[field] = Value::Null;
            assert!(!valid(&other));
            other[field] = json!(1);
            assert!(!valid(&other));
            assert!(other.as_object_mut().unwrap().remove(field).is_some());
        }
    }
    for (field, maximum) in [("line", 32), ("new_milli", 999_999_999_999_i64)] {
        let mut grant = target();
        for good in [1, maximum] {
            grant[field] = json!(good);
            assert!(valid(&grant));
        }
        for bad in [
            json!(0),
            json!(-1),
            json!(maximum + 1),
            json!(1.0),
            json!("1"),
        ] {
            grant[field] = bad;
            assert!(!valid(&grant));
        }
    }
    for field in ["line", "new_milli"] {
        let raw = format!(
            r#"{{"warehouse":"SKLAD-01","members":[{{"uid":50,"role":"quantity",
            "document":"RN-001","document_revision":1,"line":2,"new_milli":5000,"{field}":1}}]}}"#
        );
        assert!(matches!(parse(raw.as_bytes()), Err(INVALID)));
    }
}

#[test]
fn invalid_persisted_quantity_is_denied_even_with_a_matching_checksum() {
    let case = Case::create();
    let dir = case.store();
    append_steps(&dir, 1);
    let mut grants = replace(&dir, OsStr::new("0"), &policy(json!([target()]))).unwrap();
    grants.members[0].new_milli = Some(0);
    let bytes = encode(&grants).unwrap();
    fs::write(dir.join(NAME), &bytes).unwrap();
    assert_eq!(inspect(&dir), Err(DAMAGED));
    assert_eq!(replace(&dir, OsStr::new("1"), REVOKE), Err(DAMAGED));
    assert_eq!(fs::read(dir.join(NAME)).unwrap(), bytes);
    let lock = Locked::open(&dir).unwrap();
    assert_eq!(
        as_peer(&lock, WAREHOUSE, 50).and_then(|p| p.authorize_quantity("RN-001", 1, 2, 0)),
        Err(DENIED)
    );
}
