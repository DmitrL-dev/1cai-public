//! These interruption points exist only in the Rust test executable.
use super::*;
use rentgen_posting_core::model::Scenario;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) fn interrupt(stage: &str) {
    if std::env::var("RENTGEN_EXPENSE_TEST_STAGE").as_deref() == Ok(stage) {
        // No unwinding, Rust destructors, normal close path or delivery of a receipt.
        std::process::exit(71);
    }
}

struct Case(PathBuf);

impl Case {
    fn create() -> Self {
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

    fn store(&self) -> PathBuf {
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
