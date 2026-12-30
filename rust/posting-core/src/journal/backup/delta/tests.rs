use super::*;
use crate::journal::tests::Case;

fn issue(id: &str) -> Operation {
    let mut op: Operation =
        serde_json::from_slice(include_bytes!("../../../../fixtures/issue.json")).unwrap();
    op.request_id = id.into();
    op
}

fn pair() -> [Operation; 2] {
    let mut cancel = issue("FIX-C");
    cancel.command.op = "cancel".into();
    cancel.command.expected_revision = 1;
    cancel.command.lines.clear();
    let mut post = issue("FIX-P");
    post.command.expected_revision = 2;
    post.command.lines[1].milli = 10_000;
    [cancel, post]
}

fn workspace() -> (Case, History, PathBuf, String) {
    let case = Case::create();
    let mut history = Locked::open(&case.store()).unwrap().load().unwrap();
    // This owner key is legal on its own, despite its suffix.
    history.apply(issue("OWNER-P")).unwrap();
    let path = case.store().with_file_name("base");
    let bytes = encode(&history, Some(SCHEMA)).unwrap();
    publish(&path, &bytes).unwrap();
    (case, history, path, digest(&bytes))
}

#[test]
fn first_peer_upgrades_the_history_and_retries_recover_the_original_receipts() {
    let (case, mut history, base, pin) = workspace();
    let pin = OsStr::new(&pin);
    let dir = case.store();
    let file = dir.with_file_name("delta");
    let restored = dir.with_file_name("restored");
    let peer = RequestScope::Peer(22102);
    let other = RequestScope::Peer(22103);
    let receipts = pair().map(|op| history.apply_scoped(peer, op).unwrap().0);
    let rejected = history.apply_scoped(other, issue("ORDER")).unwrap().0;
    assert_eq!(rejected.step.status, "STALE_REVISION");
    Locked::open(&dir).unwrap().write(&history).unwrap();
    let summary = create(&dir, &base, pin, &file).unwrap();
    let raw = fs::read(&file).unwrap();
    let delta: Delta = serde_json::from_slice(&raw).unwrap();
    assert_eq!(delta.history_schema, "rentgen.expense.history/2");
    assert_eq!(delta.tail, history.entries[1..]);
    assert_eq!(
        summary.final_sha256,
        digest(&encode(&history, Some(SCHEMA)).unwrap())
    );
    let report = restore(&restored, &base, pin, &file, OsStr::new(&summary.sha256)).unwrap();
    assert_eq!(report, history.report().unwrap());
    let mut loaded = Locked::open(&restored).unwrap().load().unwrap();
    for (operation, receipt) in pair().into_iter().zip(receipts) {
        assert_eq!(loaded.apply_scoped(peer, operation), Ok((receipt, false)));
    }
    assert_eq!(
        loaded.apply_scoped(other, issue("ORDER")),
        Ok((rejected, false))
    );
    assert_eq!(loaded, history);
}

#[test]
fn an_unchanged_history_still_requires_a_complete_peer_correction() {
    let (case, mut history, base, _) = workspace();
    let dir = case.store();
    let out = dir.with_file_name("delta");
    let peer = RequestScope::Peer(22102);
    for (op, expected) in pair().into_iter().zip([DAMAGED, "DELTA_EMPTY"]) {
        let (receipt, appended) = history.apply_scoped(peer, op).unwrap();
        assert!(appended && receipt.step.status == "OK");
        Locked::open(&dir).unwrap().write(&history).unwrap();
        let bytes = encode(&history, Some(SCHEMA)).unwrap();
        fs::write(&base, &bytes).unwrap();
        let result = create(&dir, &base, OsStr::new(&digest(&bytes)), &out);
        assert_eq!(result.err(), Some(expected));
        assert!(!out.exists());
    }
}

#[test]
fn matching_reports_cannot_hide_a_different_key_or_initial_stock() {
    let (case, history, base, pin) = workspace();
    let dir = case.store();
    let file = dir.with_file_name("delta");
    let mut other = history.clone();
    other.entries[0].request_id = "SAME-OP".into();
    assert_eq!(other.report(), history.report());
    let mut different_stock = history.clone();
    different_stock.initial.opening[0].milli += 1;
    let mut shorter = history;
    shorter.entries.clear();
    for current in [other, different_stock, shorter] {
        Locked::open(&dir).unwrap().write(&current).unwrap();
        assert!(matches!(
            create(&dir, &base, OsStr::new(&pin), &file),
            Err(WRONG_BASE)
        ));
        assert!(!file.exists());
    }
}

#[test]
fn recomputing_the_outer_digest_cannot_hide_corruption_or_a_partial_peer_correction() {
    let (case, mut history, base, pin) = workspace();
    let dir = case.store();
    let file = dir.with_file_name("delta");
    let restored = dir.with_file_name("restored");
    let peer = RequestScope::Peer(22102);
    for op in pair() {
        history.apply_scoped(peer, op).unwrap();
    }
    Locked::open(&dir).unwrap().write(&history).unwrap();
    create(&dir, &base, OsStr::new(&pin), &file).unwrap();
    let raw = fs::read_to_string(&file).unwrap();
    let refuse = |bytes: &[u8]| {
        fs::write(&file, bytes).unwrap();
        assert_eq!(
            restore(
                &restored,
                &base,
                OsStr::new(&pin),
                &file,
                OsStr::new(&digest(bytes))
            ),
            Err(DAMAGED)
        );
        assert!(!restored.exists());
    };
    for bad in [
        raw.replacen('{', "{\"extra\":0,", 1),
        raw.replacen('{', "{\"base_entries\":1,", 1),
        raw.replace("history/2", "history/1"),
        raw.replace("U22102:FIX-P", "OWNER-P"),
        raw.replace("SKLAD-01", "SKLAD-02"),
        raw.replace("U22102:FIX-", "U22102:NEW-"),
        format!("{raw}\n"),
    ] {
        refuse(bad.as_bytes());
    }
    // These edits have both hashes recalculated and pass the general
    // History validator. No peer can commit a correction in two pieces.
    let malformed: &[fn(&mut Vec<Operation>)] = &[
        |tail| {
            tail.pop();
        },
        |tail| {
            tail.remove(0);
        },
        |tail| tail[1].request_id = "U22103:FIX-P".into(),
        |tail| tail[1].command.lines[1].milli = 120_001,
    ];
    for change in malformed {
        let mut delta: Delta = serde_json::from_str(&raw).unwrap();
        change(&mut delta.tail);
        let mut altered = history.clone();
        altered.entries.truncate(1);
        altered.entries.extend_from_slice(&delta.tail);
        altered.report().unwrap();
        delta.final_sha256 = digest(&encode(&altered, Some(SCHEMA)).unwrap());
        refuse(&delta.bytes().unwrap());
    }
    // Even an otherwise valid pair cannot straddle two backup generations.
    let mut split = history;
    split.entries.pop();
    let bytes = encode(&split, Some(SCHEMA)).unwrap();
    fs::write(&base, &bytes).unwrap();
    let pin = digest(&bytes);
    let out = dir.with_file_name("split");
    assert!(matches!(
        create(&dir, &base, OsStr::new(&pin), &out),
        Err(DAMAGED)
    ));
    assert!(!out.exists());
    let mut delta: Delta = serde_json::from_str(&raw).unwrap();
    delta.base_entries = 2;
    delta.base_sha256 = pin.clone();
    delta.tail.remove(0);
    let bytes = delta.bytes().unwrap();
    fs::write(&file, &bytes).unwrap();
    assert_eq!(
        restore(
            &restored,
            &base,
            OsStr::new(&pin),
            &file,
            OsStr::new(&digest(&bytes))
        ),
        Err(DAMAGED)
    );
    assert!(!restored.exists());
}
