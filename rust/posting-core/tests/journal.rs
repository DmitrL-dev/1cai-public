//! Exercise the Linux journal through fresh CLI processes, including concurrent writers.
#![cfg(target_os = "linux")]

use serde_json::{json, Value};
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
