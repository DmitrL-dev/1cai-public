//! Stop the test process on both sides of the one non-replacing rename.
use super::*;
use crate::journal::tests::Case;
use rentgen_posting_core::transfer::plan;
use std::process::Command;

const INPUT: &[u8] = include_bytes!("../../../fixtures/expense.json");
const OBSERVED: &[u8] = include_bytes!("../../../fixtures/expected.json");
const ARMED: &str = "transfer-armed";
const PUBLISHED: &str = "transfer-published";
const NAME: &str = "new";

fn attempt(root: &Path, plan: &Plan, through: usize) -> Result<Progress> {
    execute(
        &root.join(NAME),
        plan,
        INPUT,
        OsStr::new(&plan.digest().unwrap()),
        through,
    )
}

fn crash(root: &Path, point: &str) {
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "journal::transfer_publish::tests::interrupted_publication",
        ])
        .current_dir(root)
        .env("RENTGEN_EXPENSE_TEST_STAGE", point)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(71), "{point}");
}

fn stage(root: &Path) -> PathBuf {
    root.join(format!(".expense-transfer-{}", digest(NAME.as_bytes())))
}

// Verify the persisted data independently of the resume path.
fn journal(root: &Path, plan: &Plan, published: bool) -> PathBuf {
    let publication = stage(root).join("publication.json");
    let meta = fs::symlink_metadata(&publication).unwrap();
    assert!(meta.is_file() && meta.nlink() == 1 && owner_only(&meta));
    assert_eq!(meta.mode() & 0o7777, 0o600);
    let raw = fs::read(publication).unwrap();
    assert!(raw.ends_with(b"\n"));
    let intent: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(intent["schema"], "rentgen.expense.publication/1");
    assert_eq!(intent["plan_sha256"], plan.digest().unwrap());
    let checkpoint = fs::read(stage(root).join("checkpoint.json")).unwrap();
    assert_eq!(intent["checkpoint_sha256"], digest(&checkpoint));
    let name = intent["temporary_name"].as_str().unwrap();
    assert!(name.starts_with(".expense-init-") && !name.contains('/'));
    let (mut present, mut absent) = (root.join(name), root.join(NAME));
    if published {
        std::mem::swap(&mut present, &mut absent);
    }
    assert_eq!(
        fs::symlink_metadata(absent).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    assert!(fs::symlink_metadata(&present).unwrap().is_dir());
    let marker = fs::read(present.join("transfer.json")).unwrap();
    assert_eq!(intent["marker_sha256"], digest(&marker));
    let history = fs::read(present.join("history.json")).unwrap();
    assert_eq!(
        decode(&history, None).unwrap(),
        plan.prefix(INPUT, plan.steps()).unwrap()
    );
    present
}

// Keep each inode allocated even if an implementation removes and recreates it.
fn pin_journal(path: &Path) -> [File; 3] {
    [
        path.to_owned(),
        path.join("history.json"),
        path.join("transfer.json"),
    ]
    .map(|p| File::open(p).unwrap())
}

fn same_journal(path: &Path, original: &[File; 3]) {
    for (before, after) in original.iter().zip(pin_journal(path)) {
        let a = before.metadata().unwrap();
        let b = after.metadata().unwrap();
        assert_eq!((a.dev(), a.ino()), (b.dev(), b.ino()));
    }
}

// Detect replacements, new staging files and in-place writes. Reading may change atime.
fn fingerprint(path: &Path) -> [u8; 32] {
    let meta = fs::symlink_metadata(path).unwrap();
    let mut hash = Sha256::new();
    hash.update(meta.dev().to_le_bytes());
    hash.update(meta.ino().to_le_bytes());
    hash.update(meta.mode().to_le_bytes());
    hash.update(meta.ctime().to_le_bytes());
    hash.update(meta.ctime_nsec().to_le_bytes());
    if meta.is_dir() {
        let mut entries: Vec<_> = fs::read_dir(path)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for child in entries {
            hash.update(child.file_name().unwrap().as_bytes());
            hash.update([0]);
            hash.update(fingerprint(&child));
        }
    } else {
        assert!(meta.is_file());
        hash.update(fs::read(path).unwrap());
    }
    hash.finalize().into()
}

#[test]
fn interrupted_publication() {
    let plan = plan(INPUT, OBSERVED, "MOVE1").unwrap();
    if matches!(
        std::env::var("RENTGEN_EXPENSE_TEST_STAGE").as_deref(),
        Ok(ARMED | PUBLISHED)
    ) {
        attempt(Path::new("."), &plan, plan.steps()).unwrap();
        panic!("missing transfer publication interruption");
    }
    // Exercise a fresh rename, then each interruption again on the resume path.
    for points in [&[ARMED][..], &[PUBLISHED], &[ARMED, ARMED, PUBLISHED]] {
        let case = Case::create();
        let store = case.store();
        let root = store.parent().unwrap();
        crash(root, points[0]);
        let path = journal(root, &plan, points[0] == PUBLISHED);
        let original = pin_journal(&path);
        for &point in &points[1..] {
            crash(root, point);
            same_journal(&journal(root, &plan, point == PUBLISHED), &original);
        }
        let visible = points.last() == Some(&PUBLISHED);
        let before = fingerprint(root);
        let result = attempt(root, &plan, plan.steps()).unwrap();
        assert!(result.published);
        assert_eq!(result.resumed_from, plan.steps());
        assert_eq!(result.already_published, visible);
        same_journal(&journal(root, &plan, true), &original);
        if visible {
            assert_eq!(fingerprint(root), before);
        }
        let before = fingerprint(root);
        assert!(
            attempt(root, &plan, plan.steps())
                .unwrap()
                .already_published
        );
        assert_eq!(fingerprint(root), before);
    }
}

fn conflict(root: &Path, plan: &Plan) {
    let before = fingerprint(root);
    assert!(matches!(
        attempt(root, plan, plan.steps()),
        Err("TRANSFER_CONFLICT")
    ));
    assert_eq!(fingerprint(root), before);
}

#[test]
fn missing_or_copied_prepared_directory_cannot_be_rebuilt() {
    let case = Case::create();
    let store = case.store();
    let root = store.parent().unwrap();
    let plan = plan(INPUT, OBSERVED, "MOVE1").unwrap();
    crash(root, ARMED);
    let prepared = journal(root, &plan, false);
    let held = root.join("held");
    fs::rename(&prepared, &held).unwrap();
    conflict(root, &plan);
    DirBuilder::new().mode(0o700).create(&prepared).unwrap();
    for name in ["history.json", "transfer.json"] {
        fs::copy(held.join(name), prepared.join(name)).unwrap();
    }
    conflict(root, &plan);
    // Even a valid marker for the copy must not replace the armed identity.
    let parent = directory(root).unwrap();
    let copy = Locked::open(&prepared).unwrap();
    let stamp = marker(&copy, &parent, OsStr::new(NAME), &plan.digest().unwrap()).unwrap();
    drop(copy);
    fs::write(prepared.join("transfer.json"), stamp).unwrap();
    conflict(root, &plan);
}

fn reject_changed_evidence(root: &Path, plan: &Plan, earlier: &[u8]) {
    let checkpoint = stage(root).join("checkpoint.json");
    let complete = fs::read(&checkpoint).unwrap();
    assert_ne!(complete, earlier);
    fs::write(&checkpoint, earlier).unwrap();
    conflict(root, plan);
    fs::write(checkpoint, complete).unwrap();

    // Preserve canonical field order and LF. Only the selected digest changes.
    let publication = stage(root).join("publication.json");
    let raw = fs::read_to_string(&publication).unwrap();
    let intent: serde_json::Value = serde_json::from_str(&raw).unwrap();
    for key in ["checkpoint_sha256", "marker_sha256"] {
        let sha = intent[key].as_str().unwrap();
        let bad = raw.replacen(sha, &"0".repeat(64), 1);
        assert_ne!(raw, bad);
        fs::write(&publication, bad).unwrap();
        conflict(root, plan);
    }
    fs::write(publication, raw).unwrap();
}

#[test]
fn armed_publication_cannot_repair_a_changed_journal_or_roll_back_its_checkpoint() {
    let case = Case::create();
    let store = case.store();
    let root = store.parent().unwrap();
    let plan = plan(INPUT, OBSERVED, "MOVE1").unwrap();
    let prior = plan.steps() - 1;
    assert!(!attempt(root, &plan, prior).unwrap().published);
    let earlier = fs::read(stage(root).join("checkpoint.json")).unwrap();
    crash(root, ARMED);
    let prepared = journal(root, &plan, false);
    let original = pin_journal(&prepared);
    let shorter = encode(&plan.prefix(INPUT, prior).unwrap(), None).unwrap();
    for (path, bad) in [
        (prepared.join("history.json"), shorter),
        (prepared.join("transfer.json"), b"{}\n".to_vec()),
    ] {
        let good = fs::read(&path).unwrap();
        assert_ne!(good, bad);
        fs::write(&path, bad).unwrap();
        conflict(root, &plan);
        fs::write(path, good).unwrap();
    }
    reject_changed_evidence(root, &plan, &earlier);
    assert!(
        !attempt(root, &plan, plan.steps())
            .unwrap()
            .already_published
    );
    same_journal(&journal(root, &plan, true), &original);
    reject_changed_evidence(root, &plan, &earlier);
    let intent = stage(root).join("publication.json");
    let saved = root.join("saved-intent");
    fs::rename(&intent, &saved).unwrap();
    conflict(root, &plan);
    fs::rename(saved, intent).unwrap();
    assert!(
        attempt(root, &plan, plan.steps())
            .unwrap()
            .already_published
    );
    same_journal(&journal(root, &plan, true), &original);
}
