//! These interruption points exist only in the Rust test executable.
use super::*;
use rentgen_posting_core::{
    correction::Correction,
    model::{Line, Scenario},
};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Barrier;

pub(super) fn interrupt(stage: &str) {
    if std::env::var("RENTGEN_EXPENSE_TEST_STAGE").as_deref() == Ok(stage) {
        // No unwinding, Rust destructors, normal close path or delivery of a receipt.
        std::process::exit(71);
    }
}

pub(super) struct Case(PathBuf);

impl Case {
    pub(super) fn create() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let prefix = std::env::temp_dir();
        for _ in 0..128 {
            let id = ID.fetch_add(1, Ordering::Relaxed);
            let path = prefix.join(format!("expense-commit-{}-{id}", std::process::id()));
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => {
                    let case = Self(path);
                    let mut scenario: Scenario =
                        serde_json::from_str(include_str!("../../fixtures/expense.json")).unwrap();
                    scenario.commands.clear();
                    init(&case.store(), History::new(scenario).unwrap()).unwrap();
                    return case;
                }
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("{err}"),
            }
        }
        panic!("No fresh test directory");
    }

    pub(super) fn store(&self) -> PathBuf {
        self.0.join("journal")
    }

    fn history(&self) -> History {
        Locked::open(&self.store()).unwrap().load().unwrap()
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.0).is_ok_and(|m| m.is_dir() && owner_only(&m)) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}

fn issue() -> Operation {
    let scenario: Scenario =
        serde_json::from_str(include_str!("../../fixtures/expense.json")).unwrap();
    Operation {
        warehouse: scenario.warehouse,
        request_id: "ISSUE-1".into(),
        command: scenario.commands[0].clone(),
    }
}

fn correction_base(dir: &Path) -> String {
    application::attest(&snapshot(dir).unwrap())
        .unwrap()
        .scenario_sha256
}

fn correct(dir: &Path, id: &str, base: &str, milli: i64) -> Result<correction::Summary> {
    let op = issue();
    let change = Correction {
        warehouse: op.warehouse,
        document: op.command.document,
        expected_revision: 1,
        lines: vec![Line {
            sku: "CABLE".into(),
            milli,
        }],
    };
    correction::apply(dir, OsStr::new(id), OsStr::new(base), &change)
}

fn pair() -> [Operation; 2] {
    let mut cancel = issue();
    cancel.request_id = "FIX-C".into();
    cancel.command.op = "cancel".into();
    cancel.command.expected_revision = 1;
    cancel.command.lines.clear();
    let mut post = issue();
    post.request_id = "FIX-P".into();
    post.command.expected_revision = 2;
    post.command.lines = vec![Line {
        sku: "CABLE".into(),
        milli: 5_000,
    }];
    [cancel, post]
}

#[test]
fn interrupted_correction() {
    if std::env::var_os("RENTGEN_EXPENSE_TEST_STAGE").is_some() {
        let dir = Path::new("journal");
        correct(dir, "FIX", &correction_base(dir), 5_000).unwrap();
        panic!("Missing correction interruption");
    }
    for (stage, published) in [("prepared", false), ("renamed", true)] {
        let case = Case::create();
        let dir = case.store();
        apply(&dir, issue()).unwrap();
        let base = correction_base(&dir);
        let original = case.history();
        let mut both = original.clone();
        let [cancel, post] = pair().map(|op| both.apply(op).unwrap().0);
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "journal::tests::interrupted_correction"])
            .current_dir(&case.0)
            .env("RENTGEN_EXPENSE_TEST_STAGE", stage)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(71), "{stage}");
        assert_eq!(&case.history(), if published { &both } else { &original });
        let result = correct(&dir, "FIX", &base, 5_000).unwrap();
        assert_eq!(result.cancel, cancel);
        assert_eq!(result.post, post);
        assert_eq!(result.scenario_sha256, correction_base(&dir));
        assert_eq!(correct(&dir, "FIX", &base, 5_000), Ok(result));
        assert_eq!(case.history(), both);
    }
}

#[test]
fn concurrent_corrections_publish_one_pair_and_replay_only_the_winner() {
    let case = Case::create();
    let dir = case.store();
    apply(&dir, issue()).unwrap();
    let base = correction_base(&dir);
    let ids = ["FIRST", "FIRST", "SECOND", "SECOND"];
    let barrier = Barrier::new(ids.len());
    let submit = |id: &str| {
        barrier.wait();
        correct(&dir, id, &base, 5_000)
    };
    let results = std::thread::scope(|scope| {
        ids.map(|id| scope.spawn(move || submit(id)))
            .map(|worker| worker.join().unwrap())
    });
    assert_eq!(results[0], results[1]);
    assert_eq!(results[2], results[3]);
    let (winner, loser) = if results[0].is_ok() { (0, 2) } else { (2, 0) };
    assert_eq!(results[loser], Err("STALE_SCENARIO"));
    let receipt = results[winner].as_ref().unwrap();
    assert_eq!(receipt.cancel.position, 2);
    assert_eq!(receipt.post.position, 3);
    assert_eq!(receipt.post.step.balances[0].milli, 115_000);
    assert_eq!(case.history().entries.len(), 3);
}

#[test]
fn correction_conflicts_never_complete_or_repair_an_existing_pair() {
    let [cancel, post] = pair();
    let mut between = issue();
    between.request_id = "BETWEEN".into();
    let mut rejected = post.clone();
    rejected.command.lines[0].milli = 120_001;
    for (entries, milli) in [
        (vec![cancel.clone()], 5_000),
        (vec![post.clone()], 5_000),
        (vec![post.clone(), cancel.clone()], 5_000),
        (vec![cancel.clone(), between, post.clone()], 5_000),
        (vec![cancel.clone(), post], 5_001),
        (vec![cancel, rejected], 120_001),
    ] {
        let case = Case::create();
        let dir = case.store();
        apply(&dir, issue()).unwrap();
        let base = correction_base(&dir);
        for entry in entries {
            apply(&dir, entry).unwrap();
        }
        let before = case.history();
        assert_eq!(correct(&dir, "FIX", &base, milli), Err("REQUEST_CONFLICT"));
        assert_eq!(case.history(), before);
    }
}

#[test]
fn failed_correction_reserves_no_id_and_a_manual_pair_survives_later_requests() {
    let case = Case::create();
    let dir = case.store();
    apply(&dir, issue()).unwrap();
    let base = correction_base(&dir);
    let original = case.history();
    assert_eq!(
        correct(&dir, "FIX", &base, 120_001),
        Err("INSUFFICIENT_STOCK")
    );
    assert_eq!(case.history(), original);
    let [cancel, post] = pair().map(|op| apply(&dir, op).unwrap());
    let after = correction_base(&dir);
    let receipt = correct(&dir, "FIX", &base, 5_000).unwrap();
    assert_eq!(receipt.cancel, cancel);
    assert_eq!(receipt.post, post);
    assert_eq!(receipt.scenario_sha256, after);
    let mut later = issue();
    later.request_id = "LATER".into();
    later.command.document = "RN-002".into();
    apply(&dir, later).unwrap();
    let path = dir.join("history.json");
    let inode = fs::metadata(&path).unwrap().ino();
    assert_eq!(correct(&dir, "FIX", &base, 5_000), Ok(receipt));
    assert_eq!(correct(&dir, "FIX", &after, 5_000), Err("REQUEST_CONFLICT"));
    assert_eq!(fs::metadata(path).unwrap().ino(), inode);
    assert_eq!(case.history().entries.len(), 4);
}

#[test]
fn interrupted_writer() {
    if std::env::var_os("RENTGEN_EXPENSE_TEST_STAGE").is_some() {
        let _ = apply(Path::new("journal"), issue()).unwrap();
        panic!("The test must exit at its requested stage");
    }
    for (stage, visible) in [
        ("created", false),
        ("prepared", false),
        ("renamed", true),
        ("synced", true),
    ] {
        let case = Case::create();
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "journal::tests::interrupted_writer"])
            .current_dir(&case.0)
            .env("RENTGEN_EXPENSE_TEST_STAGE", stage)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(71), "{stage}");
        let recovered = case.history();
        assert_eq!(recovered.entries.len(), usize::from(visible), "{stage}");
        let amount = if visible {
            recovered.report().unwrap().trace.steps[0].balances[0].milli
        } else {
            recovered.initial.opening[0].milli
        };
        assert_eq!(amount, if visible { 107_500 } else { 120_000 });
        let retried = apply(&case.store(), issue()).unwrap();
        assert_eq!(retried, apply(&case.store(), issue()).unwrap());
        assert_eq!(retried.position, 1);
        assert_eq!(retried.step.status, "OK");
        assert_eq!(retried.step.balances[0].milli, 107_500);
        assert_eq!(case.history().entries, [issue()]);
        assert_eq!(case.history().report().unwrap().trace.steps, [retried.step]);
    }
}

#[test]
fn restrictive_umask_keeps_an_initial_and_updated_journal_readable() {
    const CHILD: &str = "RENTGEN_STRICT_MASK_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let history = Locked::open(Path::new("journal")).unwrap().load().unwrap();
        // SAFETY: umask has no invalid inputs. Only this isolated test process
        // changes it, no other tests or application code share the process.
        unsafe {
            libc::umask(0o777);
        }
        let store = Path::new("strict");
        init(store, history).unwrap();
        apply(store, issue()).unwrap();
        assert_eq!(
            Locked::open(store).unwrap().load().unwrap().entries.len(),
            1
        );
        return;
    }
    let case = Case::create();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "journal::tests::restrictive_umask_keeps_an_initial_and_updated_journal_readable",
        ])
        .current_dir(&case.0)
        .env(CHILD, "1")
        .status()
        .unwrap();
    assert!(status.success());
    let store = case.0.join("strict");
    assert_eq!(fs::metadata(&store).unwrap().mode() & 0o777, 0o700);
    assert_eq!(
        fs::metadata(store.join("history.json")).unwrap().mode() & 0o777,
        0o600
    );
}

#[test]
fn published_history_is_private_and_separate_from_staging() {
    let case = Case::create();
    let store = case.store();
    let path = store.join("history.json");
    let previous = fs::read(&path).unwrap();
    let other = case.0.join("other");
    fs::write(&other, b"keep").unwrap();
    let reserved = store.join(format!(".pending-{}-0", std::process::id()));
    symlink(&other, &reserved).unwrap();
    apply(&store, issue()).unwrap();
    assert_eq!(fs::read(&other).unwrap(), b"keep");
    assert!(reserved.is_symlink());
    assert_ne!(fs::read(&path).unwrap(), previous);
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
    let alias = case.0.join("alias");
    symlink(&store, &alias).unwrap();
    assert_eq!(apply(&alias, issue()), Err(UNSAFE));
    assert_eq!(apply(&alias.join(""), issue()), Err(UNSAFE));
    assert_eq!(apply(&alias.join("."), issue()), Err(UNSAFE));
    let link = case.0.join("published");
    fs::hard_link(&path, &link).unwrap();
    assert_eq!(apply(&store, issue()), Err(CORRUPT));
    fs::remove_file(&path).unwrap();
    symlink(&link, &path).unwrap();
    assert_eq!(apply(&store, issue()), Err(CORRUPT));
    fs::set_permissions(&store, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(apply(&store, issue()), Err(UNSAFE));
}

#[test]
fn interrupted_initialization() {
    if std::env::var_os("RENTGEN_EXPENSE_TEST_STAGE").is_some() {
        let history = Locked::open(Path::new("journal")).unwrap().load().unwrap();
        init(Path::new("new"), history).unwrap();
        panic!("Missing interruption");
    }
    for stage in ["created", "prepared", "renamed", "synced", "published"] {
        let case = Case::create();
        let target = case.0.join("new");
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "journal::tests::interrupted_initialization"])
            .current_dir(&case.0)
            .env("RENTGEN_EXPENSE_TEST_STAGE", stage)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(71), "{stage}");
        if stage == "published" {
            assert_eq!(init(&target, case.history()), Err("ALREADY_EXISTS"));
        } else {
            assert!(!target.try_exists().unwrap(), "{stage}");
            init(&target, case.history()).unwrap();
        }
        assert_eq!(
            Locked::open(&target).unwrap().load().unwrap(),
            case.history()
        );
    }
}

#[test]
fn interrupted_backup() {
    if std::env::var_os("RENTGEN_EXPENSE_TEST_STAGE").is_some() {
        backup::create(Path::new("journal"), Path::new("copy.json")).unwrap();
        panic!("Missing backup interruption");
    }
    for (stage, visible) in [
        ("backup-created", false),
        ("backup-prepared", false),
        ("backup-published", true),
        ("backup-synced", true),
    ] {
        let case = Case::create();
        apply(&case.store(), issue()).unwrap();
        let original = case.history();
        let expected = encode(&original, Some("rentgen.expense.backup/1")).unwrap();
        let path = case.0.join("copy.json");
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "journal::tests::interrupted_backup"])
            .current_dir(&case.0)
            .env("RENTGEN_EXPENSE_TEST_STAGE", stage)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(71), "{stage}");
        assert_eq!(case.history(), original, "{stage}");
        if !visible {
            assert_eq!(
                fs::symlink_metadata(&path).unwrap_err().kind(),
                ErrorKind::NotFound
            );
            backup::create(&case.store(), &path).unwrap();
        }
        let meta = fs::symlink_metadata(&path).unwrap();
        assert!(meta.is_file() && meta.nlink() == 1);
        assert_eq!(meta.mode() & 0o777, 0o600);
        assert_eq!(fs::read(path).unwrap(), expected, "{stage}");
    }
}
