//! Exercise publication and retries through the Linux CLI in a private directory.
#![cfg(target_os = "linux")]

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, DirBuilder, File, Permissions};
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{symlink, DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const CONFLICT: &str = "TRANSFER_CONFLICT";
const UNSAFE: &str = "UNSAFE_JOURNAL";

// Check the whole tree, including hidden checkpoints, without following links.
// Exclude atime because inspecting an input is allowed on a rejected request.
fn fingerprint(path: &Path) -> [u8; 32] {
    let meta = fs::symlink_metadata(path).unwrap();
    let mut hash = Sha256::new();
    hash.update(meta.ino().to_le_bytes());
    hash.update(meta.mode().to_le_bytes());
    hash.update(meta.ctime().to_le_bytes());
    hash.update(meta.ctime_nsec().to_le_bytes());
    if meta.is_dir() {
        let mut children: Vec<_> = fs::read_dir(path)
            .unwrap()
            .map(|item| item.unwrap().path())
            .collect();
        children.sort();
        for child in children {
            hash.update(child.file_name().unwrap().as_bytes());
            hash.update([0]);
            hash.update(fingerprint(&child));
        }
    } else if meta.is_symlink() {
        hash.update(fs::read_link(path).unwrap().as_os_str().as_bytes());
    } else {
        assert!(meta.is_file());
        hash.update(fs::read(path).unwrap());
    }
    hash.finalize().into()
}

fn transfer<'a>(dir: &'a str, run: &'a str, pin: &'a str, through: &'a str) -> [&'a str; 8] {
    [
        "journal",
        "transfer",
        dir,
        "input.json",
        "report.json",
        run,
        pin,
        through,
    ]
}

struct Case {
    root: PathBuf,
    steps: usize,
}

impl Drop for Case {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.root) {
            if !std::thread::panicking() {
                panic!("transfer cleanup failed: {error}");
            }
        }
    }
}

impl Case {
    fn new(steps: usize) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let tmp = std::env::temp_dir();
        assert!(tmp.is_absolute());
        for parent in tmp.ancestors() {
            assert!(fs::symlink_metadata(parent).unwrap().is_dir());
        }
        let root = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = tmp.join(format!(
                "rentgen-transfer-linux-{}-{id}",
                std::process::id()
            ));
            match DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => break dir,
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("transfer directory creation failed: {error}"),
            }
        };
        let case = Self { root, steps };
        let stock = json!({"sku":"S".repeat(32),"milli":999_999_999_999_i64});
        let mut commands = Vec::new();
        for revision in 0..steps {
            let (op, lines) = if revision % 2 == 0 {
                ("post", json!([stock]))
            } else {
                ("cancel", json!([]))
            };
            commands.push(json!({
                "document":"D".repeat(32),"expected_revision":revision,"op":op,"lines":lines
            }));
        }
        let input = serde_json::to_vec(&json!({
            "schema":"rentgen.expense/1","warehouse":"W".repeat(32),
            "opening":[stock],"commands":commands
        }))
        .unwrap();
        let report = rentgen_posting_core::replay(&input).unwrap();
        let mut bytes = serde_json::to_vec(&report).unwrap();
        bytes.push(b'\n');
        fs::write(case.root.join("input.json"), input).unwrap();
        fs::write(case.root.join("report.json"), bytes).unwrap();
        case
    }

    fn call(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rentgen-expense"))
            .current_dir(&self.root)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> Vec<u8> {
        let output = self.call(args);
        assert!(output.status.success() && output.stderr.is_empty());
        assert!(output.stdout.ends_with(b"\n"));
        output.stdout
    }

    fn reject(&self, args: &[&str], code: &str) {
        let before = fingerprint(&self.root);
        let output = self.call(args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(
            output.stderr == format!("{code}\n").as_bytes(),
            "expected only {code}"
        );
        assert_eq!(fingerprint(&self.root), before);
    }

    fn reject_mode(&self, args: &[&str], path: &Path, mode: u32, code: &str) {
        // Restore write access for cleanup even if the assertion on a 0500 directory fails.
        struct Reset(File, Permissions);
        impl Drop for Reset {
            fn drop(&mut self) {
                let _ = self.0.set_permissions(self.1.clone());
            }
        }
        let file = File::open(path).unwrap();
        let saved = file.metadata().unwrap().permissions();
        let reset = Reset(file, saved);
        reset
            .0
            .set_permissions(Permissions::from_mode(mode))
            .unwrap();
        assert_eq!(reset.0.metadata().unwrap().mode() & 0o7777, mode);
        self.reject(args, code);
    }

    fn pin(&self, run: &str) -> String {
        let bytes = self.ok(&["transfer-plan", "input.json", "report.json", run]);
        let plan: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(plan["run_id"], run);
        assert_eq!(plan["steps"], self.steps);
        format!("{:x}", Sha256::digest(bytes))
    }

    fn publish(&self, dir: &str, run: &str, pin: &str, retry: bool) {
        let bytes = self.ok(&transfer(dir, run, pin, &self.steps.to_string()));
        let result: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            result,
            json!({
                "schema":"rentgen.expense.transfer-progress/1","plan_sha256":pin,
                "through":self.steps,"steps":self.steps,"published":true,
                "resumed_from":if retry {self.steps} else {0},"already_published":retry
            })
        );
    }
}

#[test]
fn maximum_codes_and_last_step_survive_a_retry_but_not_a_stale_request() {
    let case = Case::new(64);
    let run = "R".repeat(20);
    let name = "J".repeat(255);
    let pin = case.pin(&run);
    case.publish(&name, &run, &pin, false);
    let dir = case.root.join(&name);
    let journal: Value =
        serde_json::from_slice(&fs::read(dir.join("history.json")).unwrap()).unwrap();
    let entries = journal["history"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 64);
    assert_eq!(entries[0]["request_id"], format!("MIG-{run}-01"));
    assert_eq!(entries[63]["request_id"], format!("MIG-{run}-64"));
    assert_eq!(
        case.ok(&["journal", "report", &name]),
        fs::read(case.root.join("report.json")).unwrap()
    );
    assert!(!dir.join("access.json").try_exists().unwrap());
    case.reject(&["journal", "permissions", &name], "NO_ACCESS_POLICY");
    case.reject(&transfer(&name, &run, &pin, "63"), CONFLICT);
    let before = fingerprint(&case.root);
    case.publish(&name, &run, &pin, true);
    assert_eq!(fingerprint(&case.root), before);
}

#[test]
fn empty_imports_distinguish_runs_even_when_all_history_bytes_match() {
    let case = Case::new(0);
    let first = case.pin("A");
    let second = case.pin("B");
    assert_ne!(first, second);
    case.publish("one", "A", &first, false);
    case.publish("two", "B", &second, false);
    assert_eq!(
        fs::read(case.root.join("one/history.json")).unwrap(),
        fs::read(case.root.join("two/history.json")).unwrap()
    );
    case.reject(&transfer("one", "B", &second, "0"), CONFLICT);
    case.publish("one", "A", &first, true);

    // Matching history bytes without the marker do not identify an import.
    case.ok(&["journal", "init", "ordinary", "input.json"]);
    assert_eq!(
        fs::read(case.root.join("ordinary/history.json")).unwrap(),
        fs::read(case.root.join("one/history.json")).unwrap()
    );
    let retry = transfer("ordinary", "A", &first, "0");
    case.reject(&retry, CONFLICT);
    // No stage exists. Do not parse, adopt, or repair an unrelated directory.
    let history = case.root.join("ordinary/history.json");
    fs::write(&history, b"damaged").unwrap();
    case.reject(&retry, CONFLICT);
    fs::remove_file(history).unwrap();
    case.reject(&retry, CONFLICT);
}

#[test]
fn a_retry_requires_the_original_private_directory_files_and_policy_state() {
    let case = Case::new(2);
    let pin = case.pin("SAME");
    case.publish("alpha", "SAME", &pin, false);
    case.publish("beta", "SAME", &pin, false);
    let retry = transfer("alpha", "SAME", &pin, "2");
    let marker = case.root.join("alpha/transfer.json");
    let original = fs::read(&marker).unwrap();
    let other = fs::read(case.root.join("beta/transfer.json")).unwrap();
    assert_ne!(original, other);
    fs::write(&marker, other).unwrap();
    case.reject(&retry, CONFLICT);
    fs::write(&marker, original).unwrap();
    case.reject_mode(&retry, &case.root, 0o1700, UNSAFE);
    let journal = case.root.join("alpha");
    for mode in [0o500, 0o1700] {
        case.reject_mode(&retry, &journal, mode, CONFLICT);
    }
    for mode in [0o400, 0o700, 0o4600] {
        case.reject_mode(&retry, &journal.join("history.json"), mode, CONFLICT);
    }
    for mode in [0o400, 0o700, 0o640] {
        case.reject_mode(&retry, &marker, mode, CONFLICT);
    }
    fs::hard_link(&marker, case.root.join("second-name")).unwrap();
    case.reject(&retry, CONFLICT);
    fs::remove_file(case.root.join("second-name")).unwrap();
    let access = journal.join("access.json");
    symlink("missing", &access).unwrap();
    case.reject(&retry, CONFLICT);
    fs::remove_file(access).unwrap();
    case.publish("alpha", "SAME", &pin, true);
    let policy = json!({"warehouse":"W".repeat(32),"members":[]});
    fs::write(case.root.join("policy.json"), policy.to_string()).unwrap();
    case.ok(&["journal", "access", "alpha", "0", "policy.json"]);
    case.reject(&retry, CONFLICT);
}

#[test]
fn same_basename_and_valid_files_do_not_authorize_a_moved_or_copied_tree() {
    let case = Case::new(1);
    for dir in ["left", "right"] {
        DirBuilder::new()
            .mode(0o700)
            .create(case.root.join(dir))
            .unwrap();
    }
    let pin = case.pin("MOVE");
    case.publish("left/live", "MOVE", &pin, false);
    let left = case.root.join("left/live");
    let right = case.root.join("right/live");
    let renamed = case.root.join("left/renamed");
    fs::rename(&left, &renamed).unwrap();
    case.reject(&transfer("left/renamed", "MOVE", &pin, "1"), CONFLICT);
    fs::rename(&renamed, &left).unwrap();
    // Keep the original inode and name, changing only the parent.
    fs::rename(&left, &right).unwrap();
    case.reject(&transfer("right/live", "MOVE", &pin, "1"), CONFLICT);
    // Restore the original parent and name, but keep the old inode allocated.
    DirBuilder::new().mode(0o700).create(&left).unwrap();
    for name in ["history.json", "transfer.json"] {
        fs::copy(right.join(name), left.join(name)).unwrap();
    }
    case.reject(&transfer("left/live", "MOVE", &pin, "1"), CONFLICT);
}

#[test]
fn a_vacated_name_cannot_publish_an_old_snapshot_even_after_a_live_apply() {
    for apply in [false, true] {
        let case = Case::new(1);
        let pin = case.pin("LIVE");
        case.publish("live", "LIVE", &pin, false);
        if apply {
            let operation = json!({
                "warehouse":"W".repeat(32),"request_id":"AFTER",
                "command":{"op":"cancel","document":"D".repeat(32),"expected_revision":1,"lines":[]}
            });
            fs::write(case.root.join("cancel.json"), operation.to_string()).unwrap();
            let raw = case.ok(&["journal", "apply", "live", "cancel.json"]);
            let receipt: Value = serde_json::from_slice(&raw).unwrap();
            assert_eq!(receipt["position"], 2);
            assert_eq!(receipt["step"]["status"], "OK");
        }
        let report = case.ok(&["journal", "report", "live"]);
        let live = case.root.join("live");
        fs::rename(&live, case.root.join("moved")).unwrap();
        case.reject(&transfer("live", "LIVE", &pin, "1"), CONFLICT);
        assert_eq!(
            fs::symlink_metadata(live).unwrap_err().kind(),
            ErrorKind::NotFound
        );
        assert_eq!(case.ok(&["journal", "report", "moved"]), report);
    }
}

#[test]
fn publication_requires_an_intact_private_intent_separate_from_the_checkpoint() {
    let case = Case::new(1);
    let pin = case.pin("PUBLISH");
    case.ok(&transfer("live", "PUBLISH", &pin, "0"));
    let stage = case
        .root
        .join(format!(".expense-transfer-{:x}", Sha256::digest(b"live")));
    assert!(stage.join("checkpoint.json").is_file());
    let intent = stage.join("publication.json");
    assert_eq!(
        fs::symlink_metadata(&intent).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    case.publish("live", "PUBLISH", &pin, false);
    let meta = fs::symlink_metadata(&intent).unwrap();
    assert!(meta.is_file() && meta.nlink() == 1 && meta.mode() & 0o7777 == 0o600);
    let retry = transfer("live", "PUBLISH", &pin, "1");
    case.reject_mode(&retry, &intent, 0o400, CONFLICT);
    let original = fs::read(&intent).unwrap();
    fs::write(&intent, b"{}\n").unwrap();
    case.reject(&retry, CONFLICT);
    // Keep the canonical JSON and hex syntax. Only the marker binding is wrong.
    let mut altered = original.clone();
    let key = b"\"marker_sha256\":\"";
    let digit = altered.windows(key.len()).position(|s| s == key).unwrap() + key.len();
    altered[digit] = if altered[digit] == b'0' { b'1' } else { b'0' };
    fs::write(&intent, altered).unwrap();
    case.reject(&retry, CONFLICT);
    fs::write(&intent, original).unwrap();
    case.publish("live", "PUBLISH", &pin, true);
    fs::remove_file(&intent).unwrap();
    case.reject(&retry, CONFLICT);
}

#[test]
fn unsafe_destinations_do_not_create_a_checkpoint_or_touch_the_link_target() {
    let case = Case::new(0);
    let pin = case.pin("PATH");
    let shared = case.root.join("shared");
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(shared, Permissions::from_mode(0o755)).unwrap();
    case.ok(&["journal", "init", "owner", "input.json"]);
    symlink("owner", case.root.join("link")).unwrap();
    symlink("absent", case.root.join("dangling")).unwrap();
    symlink(".", case.root.join("alias")).unwrap();
    for name in ["link", "dangling"] {
        case.reject(&transfer(name, "PATH", &pin, "0"), CONFLICT);
    }
    for name in [
        "-",
        "history.json",
        "access.json",
        "transfer.json",
        "checkpoint.json",
        "publication.json",
        ".expense-transfer-staged",
        ".expense-init-staged",
        ".expense-backup-staged",
        ".pending-staged",
        "trailing/",
        "trailing/.",
        "alias/new",
        "shared/new",
        "owner/new",
        "owner/../new",
    ] {
        case.reject(&transfer(name, "PATH", &pin, "0"), UNSAFE);
    }
    for name in [".expense-backup-staged", ".pending-staged"] {
        DirBuilder::new()
            .mode(0o700)
            .create(case.root.join(name))
            .unwrap();
        case.reject(&transfer(&format!("{name}/new"), "PATH", &pin, "0"), UNSAFE);
    }
    for reserved in ["access.json", "transfer.json", "publication.json"] {
        let file = case.root.join(reserved);
        fs::write(&file, b"unrelated").unwrap();
        case.reject(&transfer("new", "PATH", &pin, "0"), UNSAFE);
        fs::remove_file(file).unwrap();
    }
}

#[test]
fn mismatched_run_pin_and_noncanonical_bounds_leave_no_files() {
    let case = Case::new(1);
    let pin = case.pin("FIRST");
    case.reject(
        &transfer("new", "SECOND", &pin, "1"),
        "TRANSFER_PIN_MISMATCH",
    );
    case.reject(
        &transfer("new", &"R".repeat(21), &pin, "1"),
        "INVALID_RUN_ID",
    );
    for through in ["", "01", "+1", "2", "65", "18446744073709551616"] {
        case.reject(&transfer("new", "FIRST", &pin, through), "INVALID_STEP");
    }
}
