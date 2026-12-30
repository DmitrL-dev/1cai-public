//! Exercise the Linux journal through fresh CLI processes, including concurrent writers.
#![cfg(target_os = "linux")]

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Barrier;
use std::thread;

const DIR: &str = "store";
const APPLY: &[&str] = &["journal", "apply", DIR, "-"];

fn opening() -> Value {
    json!({
        "schema": "rentgen.expense/1", "warehouse": "W-1",
        "opening": [{"sku": "CABLE", "milli": 1000}], "commands": []
    })
}

fn post(id: &str, document: &str) -> Value {
    json!({
        "warehouse": "W-1", "request_id": id,
        "command": {"op": "post", "document": document, "expected_revision": 0,
                    "lines": [{"sku": "CABLE", "milli": 1000}]}
    })
}

fn cancel(id: &str, document: &str) -> Value {
    json!({
        "warehouse": "W-1", "request_id": id,
        "command": {"op": "cancel", "document": document, "expected_revision": 1, "lines": []}
    })
}

fn parse(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap()
}

fn success(output: Output) -> Vec<u8> {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty());
    assert!(output.stdout.ends_with(b"\n"));
    output.stdout
}

struct Workspace(PathBuf);

impl Drop for Workspace {
    fn drop(&mut self) {
        // remove_dir_all on Linux unlinks symlinks without following them.
        if let Err(error) = fs::remove_dir_all(&self.0) {
            if !thread::panicking() {
                panic!("test directory cleanup failed: {error}");
            }
        }
    }
}

impl Workspace {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let tmp = std::env::temp_dir();
        assert!(tmp.is_absolute());
        for parent in tmp.ancestors().collect::<Vec<_>>().into_iter().rev() {
            assert!(fs::symlink_metadata(parent).unwrap().is_dir());
        }
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = tmp.join(format!("rentgen-journal-{}-{id}", std::process::id()));
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("test directory creation failed: {error}"),
            }
        }
    }

    fn file(&self, name: &str, bytes: &[u8]) {
        File::create_new(self.0.join(name))
            .unwrap()
            .write_all(bytes)
            .unwrap();
    }

    fn history(&self) -> PathBuf {
        let dir = self.0.join(DIR);
        let metadata = fs::symlink_metadata(&dir).unwrap();
        assert!(metadata.is_dir());
        assert_eq!(metadata.mode() & 0o777, 0o700);
        let path = dir.join("history.json");
        let metadata = fs::symlink_metadata(&path).unwrap();
        assert!(metadata.is_file() && metadata.nlink() == 1);
        path
    }

    fn spawn(&self, args: &[&str]) -> Child {
        Command::new(env!("CARGO_BIN_EXE_rentgen-expense"))
            .current_dir(&self.0)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn call(&self, args: &[&str], input: &[u8]) -> Output {
        let mut child = self.spawn(args);
        child.stdin.take().unwrap().write_all(input).unwrap();
        child.wait_with_output().unwrap()
    }

    fn reject(&self, args: &[&str], input: &[u8], code: &str) {
        let output = self.call(args, input);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, format!("{code}\n").as_bytes());
    }

    fn init(&self) {
        let input = opening();
        let output =
            success(self.call(&["journal", "init", DIR, "-"], input.to_string().as_bytes()));
        assert_eq!(
            parse(&output),
            json!({
                "scenario": input,
                "trace": {"schema": "rentgen.expense.trace/1", "warehouse": "W-1", "steps": []}
            })
        );
        self.history();
    }

    fn apply(&self, operation: &Value) -> Vec<u8> {
        success(self.call(APPLY, operation.to_string().as_bytes()))
    }

    fn concurrent(&self, operations: &[Value]) -> Vec<Vec<u8>> {
        // Keep every child waiting for the final byte of its operation. Release
        // the pipes together and keep replies in the order of the callers.
        let pending: Vec<_> = operations
            .iter()
            .map(|op| {
                let mut child = self.spawn(APPLY);
                let mut stdin = child.stdin.take().unwrap();
                let input = op.to_string();
                stdin
                    .write_all(input.strip_suffix('}').unwrap().as_bytes())
                    .unwrap();
                (child, stdin)
            })
            .collect();
        let start = Barrier::new(pending.len());
        thread::scope(|scope| {
            let workers: Vec<_> = pending
                .into_iter()
                .map(|(child, mut stdin)| {
                    let start = &start;
                    scope.spawn(move || {
                        start.wait();
                        stdin.write_all(b"}").unwrap();
                        drop(stdin);
                        success(child.wait_with_output().unwrap())
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().unwrap())
                .collect()
        })
    }

    fn verify(&self, ordered: &[(&Value, &[u8])]) {
        let export = success(self.call(&["journal", "export", DIR], b""));
        let mut expected = opening();
        expected["commands"] = ordered
            .iter()
            .map(|(op, _)| op["command"].clone())
            .collect();
        assert_eq!(parse(&export), expected);
        let report = success(self.call(&["journal", "report", DIR], b""));
        assert_eq!(report, success(self.call(&["run", "-"], &export)));
        let end = ordered.len().to_string();
        let before = fs::read(self.history()).unwrap();
        let register = success(self.call(&["journal", "register", DIR, "0", &end], b""));
        assert_eq!(
            register,
            success(self.call(&["register", "-", "0", &end], &export))
        );
        self.reject(
            &["journal", "register", DIR, "0", "65"],
            b"",
            "INVALID_RANGE",
        );
        assert_eq!(fs::read(self.history()).unwrap(), before);
        let parsed = parse(&report);
        let steps = parsed["trace"]["steps"].as_array().unwrap();
        assert_eq!(steps.len(), ordered.len());
        for (i, (op, reply)) in ordered.iter().enumerate() {
            assert_eq!(
                parse(reply),
                json!({
                    "schema": "rentgen.expense.receipt/1", "request_id": op["request_id"],
                    "position": i + 1, "step": steps[i]
                })
            );
        }
        self.file("export.json", &export);
        let result = success(self.call(&["compare", "export.json", "-"], &report));
        assert_eq!(parse(&result), json!({"matched": true, "path": null}));
    }
}

#[test]
fn only_one_document_gets_the_last_stock_and_both_receipts_survive_cancellation() {
    let ws = Workspace::new();
    ws.init();
    let ops = [post("REQ-1", "D-1"), post("REQ-2", "D-2")];
    let replies = ws.concurrent(&ops);
    let winner = if parse(&replies[0])["position"] == 1 {
        0
    } else {
        1
    };
    let loser = 1 - winner;
    let accepted = parse(&replies[winner]);
    let refused = parse(&replies[loser]);
    assert_eq!(accepted["step"]["status"], "OK");
    assert_eq!(accepted["step"]["balances"][0]["milli"], 0);
    assert_eq!(refused["step"]["status"], "INSUFFICIENT_STOCK");
    assert_eq!(refused["step"]["movements"], json!([]));
    let undo = cancel(
        "REQ-3",
        ops[winner]["command"]["document"].as_str().unwrap(),
    );
    let undone = ws.apply(&undo);
    assert_eq!(parse(&undone)["step"]["balances"], opening()["opening"]);
    assert_eq!(ws.apply(&ops[winner]), replies[winner]);
    assert_eq!(ws.apply(&ops[loser]), replies[loser]);
    let mut fresh = ops[loser].clone();
    fresh["request_id"] = json!("REQ-4");
    let issued = ws.apply(&fresh);
    assert_eq!(parse(&issued)["step"]["status"], "OK");
    ws.verify(&[
        (&ops[winner], &replies[winner]),
        (&ops[loser], &replies[loser]),
        (&undo, &undone),
        (&fresh, &issued),
    ]);
}

#[test]
fn concurrent_retries_append_once_and_return_identical_bytes() {
    let ws = Workspace::new();
    ws.init();
    let op = post("REQ-1", "D-1");
    let replies = ws.concurrent(&vec![op.clone(); 8]);
    assert_eq!(parse(&replies[0])["step"]["status"], "OK");
    assert!(replies.iter().all(|reply| reply == &replies[0]));
    ws.file("operation.json", &serde_json::to_vec_pretty(&op).unwrap());
    let retry = success(ws.call(&["journal", "apply", DIR, "operation.json"], b""));
    assert_eq!(retry, replies[0]);
    ws.verify(&[(&op, &retry)]);
}

fn checksum(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}

#[test]
fn query_sees_the_complete_correction_even_when_its_receipt_is_lost() {
    let ws = Workspace::new();
    ws.init();
    ws.apply(&post("REQ-1", "D-1"));
    let proof = parse(&success(ws.call(&["journal", "attest", DIR], b"")));
    let base = proof["scenario_sha256"].as_str().unwrap();
    let correct = ["journal", "correct", DIR, "FIX", base, "-"];
    let change = json!({
        "warehouse":"W-1", "document":"D-1", "expected_revision":1,
        "lines":[{"sku":"CABLE", "milli":600}]
    })
    .to_string();
    let query = ["journal", "query", DIR, "-"];
    let movements = |through: usize| {
        serde_json::to_vec(&json!({
            "schema":"rentgen.expense.query/1", "after":1, "through":through,
            "text":"ВЫБРАТЬ Шаг, Действие, Количество, ОтменяетШаг ИЗ Движения",
            "parameters":{}
        }))
        .unwrap()
    };

    // No reader can receive the receipt. Hold back the final byte and EOF
    // so the first query runs strictly before the writer can commit.
    let original = fs::read(ws.history()).unwrap();
    let mut writer = ws.spawn(&correct);
    drop(writer.stdout.take().unwrap());
    let mut input = writer.stdin.take().unwrap();
    input
        .write_all(change.strip_suffix('}').unwrap().as_bytes())
        .unwrap();
    ws.reject(&query, &movements(2), "INVALID_RANGE");
    assert_eq!(fs::read(ws.history()).unwrap(), original);
    input.write_all(b"}").unwrap();
    drop(input);
    let lost = writer.wait_with_output().unwrap();
    assert_eq!(lost.status.code(), Some(2));
    assert_eq!(lost.stderr, b"WRITE_FAILED\n");

    // Inspect the committed pair before retrying, so the retry cannot mask
    // a missing replacement posting or a second cancellation.
    let committed = fs::read(ws.history()).unwrap();
    let result = parse(&success(ws.call(&query, &movements(3))));
    assert_eq!(
        result["rows"],
        json!([[2, "cancel", 1000, 1], [3, "post", -600, null]])
    );
    let retry = parse(&success(ws.call(&correct, change.as_bytes())));
    assert_eq!(retry["cancel"]["position"], 2);
    assert_eq!(retry["post"]["position"], 3);
    assert_eq!(fs::read(ws.history()).unwrap(), committed);
}

#[test]
fn restored_copy_replays_old_success_and_rejection_before_accepting_new_work() {
    let ws = Workspace::new();
    ws.init();
    let commands = [
        post("REQ-1", "DOC"),
        post("REQ-2", "OTHER"),
        cancel("REQ-3", "DOC"),
    ];
    let replies = commands.each_ref().map(|op| ws.apply(op));
    assert_eq!(parse(&replies[1])["step"]["status"], "INSUFFICIENT_STOCK");
    let snapshot = success(ws.call(&["journal", "report", DIR], b""));
    let file = "safe.json";
    let create = ["journal", "backup", DIR, file];
    let backup = parse(&success(ws.call(&create, b"")));
    let path = ws.0.join(file);
    let raw = fs::read(&path).unwrap();
    let pin = checksum(&raw);
    assert_eq!(
        backup,
        json!({"warehouse":"W-1","entries":3,"bytes":raw.len(),"sha256":pin})
    );
    let metadata = fs::symlink_metadata(&path).unwrap();
    assert_eq!(metadata.mode() & 0o777, 0o600);
    assert_eq!(metadata.nlink(), 1);
    assert_eq!(parse(&raw)["schema"], "rentgen.expense.backup/1");
    // This filename was legal for a v1 backup outside the warehouse.
    ws.reject(
        &["journal", "backup", DIR, "access.json"],
        b"",
        "UNSAFE_BACKUP",
    );
    fs::copy(&path, ws.0.join("access.json")).unwrap();
    assert_eq!(
        success(ws.call(&["journal", "restore", "old", "access.json", &pin], b"")),
        snapshot
    );
    // Further changes on either side never update the other copy.
    ws.apply(&post("REQ-4", "NEW"));
    let current = fs::read(ws.history()).unwrap();
    ws.reject(&create, b"", "ALREADY_EXISTS");
    assert_eq!(fs::read(&path).unwrap(), raw);
    ws.reject(
        &["journal", "restore", DIR, file, &pin],
        b"",
        "ALREADY_EXISTS",
    );
    let restore = ["journal", "restore", "copy", file, &pin];
    assert_eq!(success(ws.call(&restore, b"")), snapshot);
    ws.reject(&restore, b"", "ALREADY_EXISTS");
    let command = ["journal", "apply", "copy", "-"];
    for (op, reply) in commands.iter().zip(&replies).rev() {
        assert_eq!(
            &success(ws.call(&command, op.to_string().as_bytes())),
            reply
        );
    }
    assert_eq!(
        success(ws.call(&["journal", "report", "copy"], b"")),
        snapshot
    );
    let extra = post("REQ-5", "EXTRA");
    let accepted = parse(&success(ws.call(&command, extra.to_string().as_bytes())));
    assert_eq!(accepted["position"], 4);
    assert_eq!(accepted["step"]["status"], "OK");
    assert_eq!(fs::read(ws.history()).unwrap(), current);
    assert_eq!(fs::read(&path).unwrap(), raw);
}

#[test]
fn restore_rejects_wrong_pin_broken_inputs_and_links_before_publication() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let ws = Workspace::new();
    ws.init();
    ws.apply(&post("REQ-1", "DOC"));
    let file = "safe.json";
    success(ws.call(&["journal", "backup", DIR, file], b""));
    let path = ws.0.join(file);
    let raw = fs::read(&path).unwrap();
    let pin = checksum(&raw);
    let original = fs::read(ws.history()).unwrap();
    let reject = |name: &str, hash: &str, code: &str| {
        ws.reject(&["journal", "restore", "copy", name, hash], b"", code);
        assert!(!ws.0.join("copy").exists());
        assert_eq!(fs::read(ws.history()).unwrap(), original);
    };
    reject(file, &"A".repeat(64), "INVALID_SHA256");
    reject(file, &pin[..63], "INVALID_SHA256");
    reject(file, &"0".repeat(64), "BACKUP_MISMATCH");
    symlink(file, ws.0.join("alias")).unwrap();
    reject("alias", &pin, "UNSAFE_BACKUP");
    fs::hard_link(&path, ws.0.join("link")).unwrap();
    reject(file, &pin, "UNSAFE_BACKUP");
    fs::remove_file(ws.0.join("link")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    reject(file, &pin, "UNSAFE_BACKUP");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    for forbidden in ["history.json", "-", ".pending-1", ".expense-backup-1"] {
        ws.reject(&["journal", "backup", DIR, forbidden], b"", "UNSAFE_BACKUP");
        assert!(!ws.0.join(forbidden).exists());
    }
    let changed = String::from_utf8(raw.clone())
        .unwrap()
        .replace("REQ-1", "REQ-2");
    assert_ne!(changed.as_bytes(), raw);
    for bad in [
        changed.as_bytes(),
        &raw[..raw.len() - 1],
        original.as_slice(),
        &vec![b'x'; 512 * 1024 + 1],
    ] {
        fs::write(&path, bad).unwrap();
        reject(file, &checksum(bad), "CORRUPT_BACKUP");
    }
    // A structurally valid backup is still an invalid live journal.
    fs::write(ws.history(), &raw).unwrap();
    ws.reject(&["journal", "report", DIR], b"", "CORRUPT_HISTORY");
}

#[test]
fn repeated_input_failures_and_reinitialization_leave_the_journal_intact() {
    let ws = Workspace::new();
    ws.file("opening.json", opening().to_string().as_bytes());
    success(ws.call(&["journal", "init", DIR, "opening.json"], b""));
    let op = post("REQ-1", "D-1");
    let accepted = ws.apply(&op);
    let original = fs::read(ws.history()).unwrap();
    let mut conflict = op.clone();
    conflict["command"]["lines"][0]["milli"] = json!(500);
    let mut foreign = cancel("REQ-2", "D-1");
    foreign["warehouse"] = json!("W-2");
    let valid = cancel("REQ-2", "D-1");
    let mut malformed = valid.clone();
    malformed["command"]["PRIVATE_KEY"] = json!("PRIVATE_VALUE");
    let duplicate = valid.to_string().replacen(
        "\"request_id\":",
        "\"request_id\":\"PRIVATE\",\"request_id\":",
        1,
    );
    for _ in 0..2 {
        ws.reject(
            &["journal", "init", DIR, "opening.json"],
            b"",
            "ALREADY_EXISTS",
        );
        ws.reject(APPLY, conflict.to_string().as_bytes(), "REQUEST_CONFLICT");
        ws.reject(APPLY, foreign.to_string().as_bytes(), "WAREHOUSE_MISMATCH");
        ws.reject(APPLY, malformed.to_string().as_bytes(), "INVALID_OPERATION");
        ws.reject(APPLY, duplicate.as_bytes(), "INVALID_OPERATION");
        assert_eq!(fs::read(ws.history()).unwrap(), original);
    }
    assert_eq!(ws.apply(&op), accepted);
    let undone = ws.apply(&valid);
    ws.verify(&[(&op, &accepted), (&valid, &undone)]);
}

#[test]
fn damaged_history_blocks_reads_and_retries_without_repairing_the_file() {
    let ws = Workspace::new();
    ws.init();
    let op = post("REQ-1", "D-1");
    ws.apply(&op);
    let original = fs::read_to_string(ws.history()).unwrap();
    // The replacement is a valid request ID. The old digest must no longer match.
    let altered = original.replace("REQ-1", "REQ-9");
    assert_ne!(original, altered);
    assert!(parse(altered.as_bytes()).is_object());
    for damaged in [altered.as_bytes(), b"{\"PRIVATE_TRUNCATED\":"] {
        OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(ws.history())
            .unwrap()
            .write_all(damaged)
            .unwrap();
        ws.reject(&["journal", "report", DIR], b"", "CORRUPT_HISTORY");
        ws.reject(&["journal", "export", DIR], b"", "CORRUPT_HISTORY");
        ws.reject(APPLY, op.to_string().as_bytes(), "CORRUPT_HISTORY");
        assert_eq!(fs::read(ws.history()).unwrap(), damaged);
    }
}
