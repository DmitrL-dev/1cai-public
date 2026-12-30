//! Round-trip a full backup and its delta through independent Linux CLI processes.
#![cfg(target_os = "linux")]

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{symlink, DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn parse(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap()
}

// Include the input files, foreign paths and any unpublished outputs. Ignore atime.
fn fingerprint(path: &Path) -> [u8; 32] {
    let meta = fs::symlink_metadata(path).unwrap();
    let mut hash = Sha256::new();
    hash.update(meta.ino().to_le_bytes());
    hash.update(meta.mode().to_le_bytes());
    hash.update(meta.ctime().to_le_bytes());
    hash.update(meta.ctime_nsec().to_le_bytes());
    if meta.is_dir() {
        let mut paths: Vec<_> = fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        paths.sort();
        for child in paths {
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

struct Case(PathBuf);

impl Drop for Case {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            if !std::thread::panicking() {
                panic!("delta test cleanup failed: {error}");
            }
        }
    }
}

impl Case {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let tmp = std::env::temp_dir();
        assert!(tmp.is_absolute());
        for parent in tmp.ancestors().collect::<Vec<_>>().into_iter().rev() {
            assert!(fs::symlink_metadata(parent).unwrap().is_dir());
        }
        let case = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let root = tmp.join(format!("rentgen-delta-{}-{id}", std::process::id()));
            match DirBuilder::new().mode(0o700).create(&root) {
                Ok(()) => break Self(root),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("delta test directory creation failed: {e}"),
            }
        };
        case.write("opening", include_bytes!("../fixtures/opening.json"));
        case.write("issue", include_bytes!("../fixtures/issue.json"));
        case.write("cancel", include_bytes!("../fixtures/cancel.json"));
        case.ok(&["init", "live", "opening"]);
        case
    }

    fn write(&self, name: &str, data: &[u8]) {
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(self.0.join(name))
            .unwrap()
            .write_all(data)
            .unwrap();
    }

    fn private(&self, name: &str) -> Vec<u8> {
        let path = self.0.join(name);
        let meta = fs::symlink_metadata(&path).unwrap();
        assert!(meta.is_file() && meta.nlink() == 1);
        assert_eq!(meta.mode() & 0o7777, 0o600);
        fs::read(path).unwrap()
    }

    fn call(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rentgen-expense"))
            .current_dir(&self.0)
            .arg("journal")
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> Vec<u8> {
        let output = self.call(args);
        assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty() && output.stdout.ends_with(b"\n"));
        output.stdout
    }

    fn reject(&self, args: &[&str], code: &str) {
        let before = fingerprint(&self.0);
        let output = self.call(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert_eq!(output.stderr, format!("{code}\n").as_bytes(), "{args:?}");
        assert_eq!(fingerprint(&self.0), before, "{args:?}");
    }

    fn backup(&self, dir: &str, file: &str) -> String {
        let receipt = parse(&self.ok(&["backup", dir, file]));
        let pin = digest(&self.private(file));
        assert_eq!(receipt["sha256"], pin);
        pin
    }

    fn create_delta_from_opening(&self) -> (String, String) {
        let base = self.backup("live", "base");
        self.ok(&["apply", "live", "issue"]);
        self.ok(&["backup-delta", "live", "base", &base, "delta"]);
        (base, digest(&self.private("delta")))
    }
}

#[test]
fn restore_preserves_exact_backup_and_replays_a_refusal_after_stock_returns() {
    let case = Case::new();
    case.write(
        "policy",
        br#"{"warehouse":"SKLAD-01","members":[{"uid":22102,"role":"post"}]}"#,
    );
    let policy = case.ok(&["access", "live", "0", "policy"]);
    let first = case.ok(&["apply", "live", "issue"]);
    let base = case.backup("live", "base");
    let refused = json!({
        "warehouse":"SKLAD-01", "request_id":"SECOND",
        "command":{"op":"post", "document":"RN-002", "expected_revision":0,
                   "lines":[{"sku":"CABLE","milli":120000}]}
    });
    case.write("second", &serde_json::to_vec(&refused).unwrap());
    let denial = case.ok(&["apply", "live", "second"]);
    assert_eq!(parse(&denial)["step"]["status"], "INSUFFICIENT_STOCK");
    // No movement since the full backup, but the new receipt still needs a backup.
    let only_refusal = parse(&case.ok(&["backup-delta", "live", "base", &base, "refusal"]));
    assert_eq!(only_refusal["added_entries"], 1);
    assert_eq!(parse(&case.private("refusal"))["tail"], json!([refused]));
    let cancel = case.ok(&["apply", "live", "cancel"]);
    assert_eq!(parse(&cancel)["step"]["balances"][0]["milli"], 120000);
    let report = case.ok(&["report", "live"]);
    let final_pin = case.backup("live", "full");
    let before = fingerprint(&case.0.join("live"));
    let summary = parse(&case.ok(&["backup-delta", "live", "base", &base, "delta"]));
    let raw = case.private("delta");
    let pin = digest(&raw);
    assert!(raw.ends_with(b"}\n"));
    assert_eq!(
        parse(&raw),
        json!({
            "schema":"rentgen.expense.delta/1", "base_sha256":base, "final_sha256":final_pin,
            "warehouse":"SKLAD-01", "base_entries":1, "history_schema":"rentgen.expense.history/1",
            "tail":[refused, parse(include_bytes!("../fixtures/cancel.json"))]
        })
    );
    assert_eq!(
        summary,
        json!({
            "schema":"rentgen.expense.delta-receipt/1", "sha256":pin, "bytes":raw.len(),
            "base_sha256":base, "final_sha256":final_pin, "warehouse":"SKLAD-01",
            "base_entries":1, "added_entries":2, "entries":3
        })
    );
    assert_eq!(fingerprint(&case.0.join("live")), before);
    assert_eq!(
        case.ok(&["restore-delta", "copy", "base", &base, "delta", &pin]),
        report
    );
    let copy = case.0.join("copy");
    assert_eq!(fs::symlink_metadata(&copy).unwrap().mode() & 0o7777, 0o700);
    case.reject(&["permissions", "copy"], "NO_ACCESS_POLICY");
    let restored = fingerprint(&copy);
    for (name, receipt) in [("cancel", cancel), ("second", denial), ("issue", first)] {
        assert_eq!(case.ok(&["apply", "copy", name]), receipt);
    }
    assert_eq!(fingerprint(&copy), restored);
    assert_eq!(case.backup("copy", "restored"), final_pin);
    assert_eq!(case.private("restored"), case.private("full"));
    assert_eq!(case.ok(&["access", "copy", "0", "policy"]), policy);
    assert_eq!(fingerprint(&case.0.join("live")), before);
    assert_eq!(digest(&case.private("base")), base);
    assert_eq!(case.private("delta"), raw);
}

#[test]
fn a_valid_but_divergent_journal_cannot_supply_the_prefix_or_replace_a_backup() {
    let case = Case::new();
    case.ok(&["apply", "live", "issue"]);
    let base = case.backup("live", "base");
    case.reject(
        &["backup-delta", "live", "base", &base, "delta"],
        "DELTA_EMPTY",
    );
    // Both histories have the same warehouse, opening, stock and request ID.
    // The operation belongs to a different document.
    case.ok(&["init", "other", "opening"]);
    let mut other = parse(include_bytes!("../fixtures/issue.json"));
    other["command"]["document"] = json!("RN-OTHER");
    case.write("another", &serde_json::to_vec(&other).unwrap());
    case.ok(&["apply", "other", "another"]);
    let foreign = case.backup("other", "foreign");
    case.ok(&["apply", "live", "cancel"]);
    case.reject(
        &["backup-delta", "live", "foreign", &foreign, "delta"],
        "BASE_MISMATCH",
    );
    let create = ["backup-delta", "live", "base", &base, "delta"];
    case.ok(&create);
    let pin = digest(&case.private("delta"));
    case.reject(
        &["restore-delta", "copy", "foreign", &foreign, "delta", &pin],
        "BASE_MISMATCH",
    );
    case.reject(&create, "ALREADY_EXISTS");
    case.reject(
        &["backup-delta", "live", "base", &base, "foreign"],
        "ALREADY_EXISTS",
    );
    case.reject(
        &["restore-delta", "other", "base", &base, "delta", &pin],
        "ALREADY_EXISTS",
    );
}

#[test]
fn independent_pins_and_structural_errors_have_distinct_cli_diagnostics() {
    let case = Case::new();
    let (base, pin) = case.create_delta_from_opening();
    let wrong = "0".repeat(64);
    for (hash, base_error, delta_error) in [
        ("bad", "INVALID_SHA256", "INVALID_SHA256"),
        (wrong.as_str(), "BACKUP_MISMATCH", "DELTA_MISMATCH"),
    ] {
        case.reject(&["backup-delta", "live", "base", hash, "new"], base_error);
        case.reject(
            &["restore-delta", "copy", "base", hash, "delta", &pin],
            base_error,
        );
        case.reject(
            &["restore-delta", "copy", "base", &base, "delta", hash],
            delta_error,
        );
    }
    let broken = b"{}\n";
    case.write("broken", broken);
    let correct = digest(broken);
    case.reject(
        &["backup-delta", "live", "broken", &correct, "new"],
        "CORRUPT_BACKUP",
    );
    case.reject(
        &["restore-delta", "copy", "broken", &correct, "delta", &pin],
        "CORRUPT_BACKUP",
    );

    // Keep every header byte, including its field order, and recompute the outer pin.
    let raw = String::from_utf8(case.private("delta")).unwrap();
    let (header, _) = raw.split_once("\"tail\":").unwrap();
    for (file, tail) in [("empty", "[]"), ("malformed", "{}")] {
        let bytes = format!("{header}\"tail\":{tail}}}\n");
        case.write(file, bytes.as_bytes());
        case.reject(
            &[
                "restore-delta",
                "copy",
                "base",
                &base,
                file,
                &digest(bytes.as_bytes()),
            ],
            "CORRUPT_DELTA",
        );
    }
}

#[test]
fn input_links_and_occupied_output_paths_are_never_followed() {
    let case = Case::new();
    let (base, pin) = case.create_delta_from_opening();
    symlink("base", case.0.join("alias-base")).unwrap();
    symlink("delta", case.0.join("alias-delta")).unwrap();
    symlink("live", case.0.join("alias-dir")).unwrap();
    case.reject(
        &["backup-delta", "live", "alias-base", &base, "new"],
        "UNSAFE_BACKUP",
    );
    case.reject(
        &["restore-delta", "copy", "base", &base, "alias-delta", &pin],
        "UNSAFE_BACKUP",
    );
    case.reject(
        &["backup-delta", "live", "base", &base, "alias-delta"],
        "ALREADY_EXISTS",
    );
    case.reject(
        &["restore-delta", "alias-dir", "base", &base, "delta", &pin],
        "ALREADY_EXISTS",
    );
    case.reject(
        &["backup-delta", "live", "base", &base, "live/access.json"],
        "UNSAFE_BACKUP",
    );
    case.write("readable", &case.private("delta"));
    fs::set_permissions(case.0.join("readable"), fs::Permissions::from_mode(0o640)).unwrap();
    case.reject(
        &["restore-delta", "copy", "base", &base, "readable", &pin],
        "UNSAFE_BACKUP",
    );
    fs::hard_link(case.0.join("delta"), case.0.join("other-name")).unwrap();
    case.reject(
        &["restore-delta", "copy", "base", &base, "delta", &pin],
        "UNSAFE_BACKUP",
    );
}
