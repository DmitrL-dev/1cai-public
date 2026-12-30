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
fn quantity_pair_upgrades_a_legacy_delta_and_recovers_the_original_reply() {
    let (case, mut history, base, pin) = workspace();
    let dir = case.store();
    let path = dir.with_file_name("quantity-delta");
    let restored = dir.with_file_name("quantity-restored");
    let [cancel, post] = pair().map(|op| op.command);
    let apply = |h: &mut History| h.apply_quantity_pair(22102, "FIX", &cancel, &post);
    let (receipts, appended) = apply(&mut history).unwrap();
    assert!(appended);
    assert_eq!(receipts[0].request_id, "Q22102:FIX-C");
    assert_eq!(receipts[1].request_id, "Q22102:FIX-P");
    assert_eq!(receipts[1].step.revision, 3);
    let other = RequestScope::Peer(22103);
    history.apply_scoped(other, issue("FIX")).unwrap();
    assert_eq!(history.schema, "rentgen.expense.history/3");
    let report = history.report().unwrap();
    assert_eq!(check_pairs(&history, &report, 2), Err(DAMAGED));
    Locked::open(&dir).unwrap().write(&history).unwrap();
    let pin = OsStr::new(&pin);
    let delta = create(&dir, &base, pin, &path).unwrap();
    let loaded = restore(&restored, &base, pin, &path, OsStr::new(&delta.sha256)).unwrap();
    assert_eq!(loaded, report);
    let mut saved = Locked::open(&restored).unwrap().load().unwrap();
    assert_eq!(apply(&mut saved), Ok((receipts, false)));
    assert_eq!(saved, history);
    for uid in [0, 65_534, 2_147_483_648, u32::MAX] {
        let mut bad = saved.clone();
        bad.entries[1].request_id = format!("Q{uid}:FIX-C");
        bad.entries[2].request_id = format!("Q{uid}:FIX-P");
        assert_eq!(bad.report(), Err("CORRUPT_HISTORY"));
    }
    for n in 0..11 {
        let mut bad = saved.clone();
        match n {
            0 => {
                bad.entries.remove(1);
            }
            1 => {
                bad.entries.remove(2);
            }
            2 => bad.entries[2].request_id = "Q22103:FIX-P".into(),
            3 => bad.entries[1].request_id = "Q022102:FIX-C".into(),
            4 => bad.entries[3].request_id = "U22102:FIX".into(),
            5 => bad.entries[2].command.lines[2].milli += 1,
            6 => bad.entries[2].command.lines[1].milli = 7500,
            7 => bad.entries[2].command.lines.swap(0, 1),
            8 => bad.entries[2].command.lines[1].sku = "SOCKET".into(),
            9 => bad.entries[2].command.lines[1].milli = 120_000,
            _ => bad.schema = "rentgen.expense.history/2".into(),
        }
        assert_eq!(bad.report(), Err("CORRUPT_HISTORY"), "variant {n}");
    }
}

#[test]
fn unsuccessful_quantity_changes_never_leave_a_half_pair() {
    let (_case, history, _, _) = workspace();
    let [cancel, post] = pair().map(|op| op.command);
    let mut copy = history.clone();
    let mut changed = post.clone();
    changed.lines[0].milli += 1;
    for (uid, id, after) in [
        (0, "FIX", &post),
        (65_534, "FIX", &post),
        (2_147_483_648, "FIX", &post),
        (22102, "FIX-C", &post),
        (22102, "FIX", &changed),
    ] {
        assert!(copy.apply_quantity_pair(uid, id, &cancel, after).is_err());
        assert_eq!(copy, history);
    }
    let q = RequestScope::Quantity(22102);
    assert_eq!(
        copy.apply_scoped(q, issue("FIX-C")),
        Err("INVALID_OPERATION")
    );
    assert_eq!(copy, history);
}

#[test]
fn full_copies_refuse_an_incomplete_peer_pair_even_after_a_valid_quantity_change() {
    let (case, mut history, _, _) = workspace();
    let dir = case.store();
    let saved = dir.with_file_name("partial");
    let restored = dir.with_file_name("restored");
    let [cancel, post] = pair().map(|op| op.command);
    history
        .apply_quantity_pair(22102, "FIX", &cancel, &post)
        .unwrap();
    let [mut cancel, mut post] = pair();
    cancel.command.expected_revision = 3;
    post.command.expected_revision = 4;
    let peer = RequestScope::Peer(22103);
    assert_eq!(
        history.apply_scoped(peer, cancel).unwrap().0.step.status,
        "OK"
    );
    Locked::open(&dir).unwrap().write(&history).unwrap();
    assert_eq!(super::super::create(&dir, &saved).err(), Some(CORRUPT));
    assert!(!saved.exists());
    // Simulate an externally supplied, consistently hashed but incomplete copy.
    let bytes = encode(&history, Some(SCHEMA)).unwrap();
    publish(&saved, &bytes).unwrap();
    assert_eq!(
        super::super::restore(&restored, &saved, OsStr::new(&digest(&bytes))),
        Err(CORRUPT_BACKUP)
    );
    assert!(!restored.exists());
    assert_eq!(fs::read(&saved).unwrap(), bytes);

    assert_eq!(
        history.apply_scoped(peer, post).unwrap().0.step.status,
        "OK"
    );
    Locked::open(&dir).unwrap().write(&history).unwrap();
    let full = dir.with_file_name("complete");
    let pin = super::super::create(&dir, &full).unwrap().sha256;
    assert_eq!(
        super::super::restore(&restored, &full, OsStr::new(&pin)),
        history.report()
    );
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
