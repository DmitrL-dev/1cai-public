use super::inspect;
use crate::journal::{backup, digest, encode, tests::Case, Locked};
use rentgen_posting_core::{
    history::{History, Operation, RequestScope},
    register,
};
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;

struct Saved {
    path: PathBuf,
    pin: String,
}

fn save(case: &Case, name: &str, history: &History) -> Saved {
    // Even the broken correction cases pass the general history validator
    // and carry fresh inner and outer digests.
    history.report().unwrap();
    let path = case.store().with_file_name(name);
    let bytes = encode(history, Some(backup::SCHEMA)).unwrap();
    backup::publish(&path, &bytes).unwrap();
    Saved {
        path,
        pin: digest(&bytes),
    }
}

fn compare(base: &Saved, current: &Saved) -> Result<Value, &'static str> {
    let state = || {
        [base, current].map(|file| {
            let info = fs::symlink_metadata(&file.path).unwrap();
            let sha = digest(&fs::read(&file.path).unwrap());
            (info.dev(), info.ino(), info.mode(), sha)
        })
    };
    let before = state();
    let result = inspect(
        &base.path,
        OsStr::new(&base.pin),
        &current.path,
        OsStr::new(&current.pin),
    );
    assert_eq!(state(), before);
    result.map(|value| serde_json::to_value(value).unwrap())
}

fn empty(case: &Case) -> History {
    Locked::open(&case.store()).unwrap().load().unwrap()
}

fn issue(id: &str) -> Operation {
    let mut op: Operation =
        serde_json::from_slice(include_bytes!("../../../../fixtures/issue.json")).unwrap();
    op.request_id = id.into();
    op
}

fn posted(case: &Case) -> History {
    let mut history = empty(case);
    // Only shared request IDs reserve this suffix for a correction.
    history.apply(issue("OWNER-P")).unwrap();
    history
}

fn corrected(case: &Case) -> History {
    let mut history = posted(case);
    let mut cancel: Operation =
        serde_json::from_slice(include_bytes!("../../../../fixtures/cancel.json")).unwrap();
    cancel.request_id = "FIX-C".into();
    let mut post = issue("FIX-P");
    post.command.expected_revision = 2;
    post.command.lines[1].milli = 10_000;
    for op in [cancel, post] {
        let (receipt, added) = history.apply_scoped(RequestScope::Peer(22102), op).unwrap();
        assert!(added && receipt.step.status == "OK");
    }
    history
}

#[test]
fn identical_empty_and_shared_backups_have_no_missing_steps_or_register() {
    let case = Case::create();
    for history in [empty(&case), corrected(&case)] {
        let n = history.entries.len();
        let base = save(&case, &format!("base-{n}"), &history);
        let current = save(&case, &format!("current-{n}"), &history);
        assert_eq!(base.pin, current.pin);
        assert_eq!(
            compare(&base, &current).unwrap(),
            json!({
                "schema":"rentgen.expense.backup-comparison/1","warehouse":"SKLAD-01",
                "base_sha256":base.pin,"current_sha256":current.pin,
                "base_entries":n,"current_entries":n,"status":"identical","missing":[],"register":null
            })
        );
    }
}

#[test]
fn missing_steps_include_the_whole_correction_and_rejections_without_private_keys() {
    let case = Case::create();
    let base = save(&case, "owner", &posted(&case));
    let mut history = corrected(&case);
    let fixed = save(&case, "fixed", &history);
    let peer = RequestScope::Peer(22103);
    history.apply_scoped(peer, issue("STALE")).unwrap();
    let mut cancel: Operation =
        serde_json::from_slice(include_bytes!("../../../../fixtures/cancel.json")).unwrap();
    cancel.command.document = "RN-002".into();
    cancel.command.expected_revision = 0;
    history.apply_scoped(peer, cancel).unwrap();
    let current = save(&case, "current", &history);
    let bytes = serde_json::to_vec(&history.report().unwrap().scenario).unwrap();
    let window = register::query(&bytes, 1, 5).unwrap();
    assert_eq!(window.movements[0].reverses_step, Some(1));
    assert_eq!(window.balances[0].closing_milli, 105_000);
    let full = compare(&base, &current).unwrap();
    assert_eq!(
        full,
        json!({
            "schema":"rentgen.expense.backup-comparison/1","warehouse":"SKLAD-01",
            "base_sha256":base.pin,"current_sha256":current.pin,
            "base_entries":1,"current_entries":5,"status":"extended",
            "missing":[
                {"step":2,"document":"RN-001","op":"cancel","revision":2,"status":"OK","posted":false},
                {"step":3,"document":"RN-001","op":"post","revision":3,"status":"OK","posted":true},
                {"step":4,"document":"RN-001","op":"post","revision":3,"status":"STALE_REVISION","posted":true},
                {"step":5,"document":"RN-002","op":"cancel","revision":0,"status":"NOT_POSTED","posted":false}
            ],
            "register":window
        })
    );
    let rejected = compare(&fixed, &current).unwrap();
    assert_eq!(rejected["status"], "extended");
    assert_eq!(
        rejected["missing"],
        json!([full["missing"][2], full["missing"][3]])
    );
    assert_eq!(
        rejected["register"],
        json!(register::query(&bytes, 3, 5).unwrap())
    );
    assert_eq!(rejected["register"]["movements"], json!([]));
    assert_eq!(rejected["register"]["rejected"], 2);
    assert_eq!(compare(&current, &base), Err("BACKUP_REVERSED"));
    assert_eq!(compare(&current, &fixed), Err("BACKUP_REVERSED"));
}

#[test]
fn matching_outcomes_do_not_hide_a_changed_key_command_or_opening() {
    let case = Case::create();
    let mut history = posted(&case);
    history
        .apply_scoped(RequestScope::Peer(22102), issue("OLD"))
        .unwrap();
    let base = save(&case, "base", &history);
    let mut longer = history.clone();
    longer.apply(issue("TAIL")).unwrap();
    let longer = save(&case, "longer", &longer);
    let mut key = history.clone();
    key.entries[1].request_id = "U22102:NEW".into();
    assert_eq!(key.report(), history.report());
    let mut peer = history.clone();
    peer.entries[1].request_id = "U22103:OLD".into();
    assert_eq!(peer.report(), history.report());
    let mut order = history.clone();
    order.entries[0].command.lines.swap(1, 2);
    let mut rejected = history.clone();
    rejected.entries[1].command.lines[0].milli += 1;
    for changed in [&order, &rejected] {
        assert_eq!(
            changed.report().unwrap().trace,
            history.report().unwrap().trace
        );
    }
    let mut stock = history;
    stock.initial.opening[0].milli += 1;
    for (i, changed) in [key, peer, order, rejected, stock].iter().enumerate() {
        let other = save(&case, &format!("other-{i}"), changed);
        assert_eq!(compare(&base, &other), Err("BACKUP_DIVERGED"));
        assert_eq!(compare(&longer, &other), Err("BACKUP_DIVERGED"));
        assert_eq!(compare(&other, &longer), Err("BACKUP_DIVERGED"));
    }
    // The unrelated second entry is not a cut through the valid pair at 2–3.
    let fixed = save(&case, "fixed", &corrected(&case));
    assert_eq!(compare(&fixed, &base), Err("BACKUP_DIVERGED"));
    assert_eq!(compare(&base, &fixed), Err("BACKUP_DIVERGED"));
}

#[test]
fn a_broken_shared_pair_is_corrupt_on_either_side_even_with_matching_pins() {
    let case = Case::create();
    let history = corrected(&case);
    let valid = save(&case, "valid", &history);
    let edits: &[fn(&mut Vec<Operation>)] = &[
        |rows| {
            rows.pop();
        },
        |rows| {
            rows.remove(1);
        },
        |rows| rows[2].request_id = "U22103:FIX-P".into(),
        |rows| rows[2].command.lines[1].milli = 120_001,
        |rows| {
            rows[2].command.document = "RN-002".into();
            rows[2].command.expected_revision = 0;
        },
    ];
    for (i, edit) in edits.iter().enumerate() {
        let mut broken = history.clone();
        edit(&mut broken.entries);
        let bad = save(&case, &format!("bad-{i}"), &broken);
        let copy = save(&case, &format!("copy-{i}"), &broken);
        assert_eq!(compare(&bad, &valid), Err("CORRUPT_BACKUP"));
        assert_eq!(compare(&valid, &bad), Err("CORRUPT_BACKUP"));
        assert_eq!(compare(&bad, &copy), Err("CORRUPT_BACKUP"));
    }
}

#[test]
fn both_full_backups_require_their_own_pin_and_private_file() {
    let case = Case::create();
    let base = save(&case, "base", &empty(&case));
    let current = save(&case, "current", &posted(&case));
    assert_ne!(base.pin, current.pin);
    for (a, b, error) in [
        (&current.pin[..], &current.pin[..], "BACKUP_MISMATCH"),
        (&base.pin[..], &base.pin[..], "BACKUP_MISMATCH"),
        ("bad", &current.pin[..], "INVALID_SHA256"),
        (&base.pin[..], "bad", "INVALID_SHA256"),
    ] {
        let result = inspect(&base.path, OsStr::new(a), &current.path, OsStr::new(b));
        assert_eq!(result.unwrap_err(), error);
    }
    fs::set_permissions(&current.path, fs::Permissions::from_mode(0o640)).unwrap();
    assert_eq!(compare(&base, &current), Err("UNSAFE_BACKUP"));
    assert_eq!(compare(&current, &base), Err("UNSAFE_BACKUP"));
}
