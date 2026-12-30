//! Output paths must never occupy journal metadata or invalidate a transfer.
#![cfg(target_os = "linux")]

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, DirBuilder, Permissions};
use std::io::ErrorKind;
use std::os::unix::fs::{symlink, DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const OPENING: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/opening.json");
const ISSUE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/issue.json");
const SCENARIO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/expense.json");
const REPORT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/expected.json");

struct Workspace(PathBuf);

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            if !std::thread::panicking() {
                panic!("journal destination cleanup failed: {error}");
            }
        }
    }
}

fn workspace() -> Workspace {
    let tmp = std::env::temp_dir();
    assert!(tmp.is_absolute());
    for parent in tmp.ancestors() {
        assert!(fs::symlink_metadata(parent).unwrap().is_dir());
    }
    for suffix in 0..128 {
        let path = tmp.join(format!(
            "rentgen-destinations-{}-{suffix}",
            std::process::id()
        ));
        match DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => return Workspace(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("journal destination setup failed: {e}"),
        }
    }
    panic!("no free workspace")
}

fn cli(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rentgen-expense"))
        .current_dir(cwd)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn success(cwd: &Path, args: &[&str]) -> Vec<u8> {
    let out = cli(cwd, args);
    assert!(out.status.success() && out.stderr.is_empty(), "{args:?}");
    out.stdout
}

#[test]
fn reserved_destinations_are_refused_even_from_inside_staging() {
    let area = workspace();
    let root = area.0.join("ordinary");
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, Permissions::from_mode(0o755)).unwrap();
    success(&root, &["journal", "init", "live", OPENING]);
    // Backups with ordinary names may still be kept inside the live journal.
    success(&root, &["journal", "backup", "live", "live/base"]);
    success(&root, &["journal", "apply", "live", ISSUE]);
    let store = root.join("live");
    let live = store.to_str().unwrap();
    let base = format!("{live}/base");
    let delta = format!("{live}/delta");
    let pin = |file: &str| format!("{:x}", Sha256::digest(fs::read(file).unwrap()));
    let first = pin(&base);
    success(
        &root,
        &["journal", "backup-delta", live, &base, &first, &delta],
    );
    let second = pin(&delta);
    for file in [&base, &delta] {
        assert_eq!(fs::metadata(file).unwrap().mode() & 0o7777, 0o600);
    }
    let frozen = fs::read(store.join("history.json")).unwrap();
    let protected = |cwd: &Path, name: &str, files: bool| {
        let reject = |args: &[&str], code: &str| {
            let out = cli(cwd, args);
            assert_eq!(out.status.code(), Some(2), "{args:?}");
            assert!(out.stdout.is_empty());
            assert_eq!(out.stderr, format!("{code}\n").as_bytes(), "{args:?}");
            assert_eq!(
                fs::symlink_metadata(cwd.join(name)).unwrap_err().kind(),
                ErrorKind::NotFound
            );
        };
        reject(&["journal", "init", name, OPENING], "UNSAFE_JOURNAL");
        reject(
            &["journal", "restore", name, &base, &first],
            "UNSAFE_JOURNAL",
        );
        let restore = [
            "journal",
            "restore-delta",
            name,
            &base,
            &first,
            &delta,
            &second,
        ];
        reject(&restore, "UNSAFE_JOURNAL");
        if files {
            reject(&["journal", "backup", live, name], "UNSAFE_BACKUP");
            reject(
                &["journal", "backup-delta", live, &base, &first, name],
                "UNSAFE_BACKUP",
            );
        }
    };
    for name in [
        "-",
        "history.json",
        "access.json",
        "transfer.json",
        "publication.json",
        "checkpoint.json",
    ] {
        protected(&root, name, true);
    }
    protected(&store, "access.json", true);
    protected(&store, "child", false);
    for name in ["checkpoint.json", "publication.json"] {
        let marker = root.join(name);
        symlink("absent", &marker).unwrap();
        protected(&root, "out", true);
        fs::remove_file(marker).unwrap();
    }
    for name in [
        ".pending-1",
        ".expense-init-2",
        ".expense-backup-3",
        ".expense-transfer-4",
    ] {
        protected(&root, name, true);
        let nested = root.join(name).join("sub");
        fs::create_dir_all(&nested).unwrap();
        protected(&nested, "out", true);
    }
    symlink(".expense-init-2", root.join("alias")).unwrap();
    protected(&root, "alias/sub/out", true);

    let plan = success(&root, &["transfer-plan", SCENARIO, REPORT, "OUTPUT"]);
    let hash = format!("{:x}", Sha256::digest(plan));
    // A relative target in an empty private staging directory must not rely
    // on the spelling of argv or on the checkpoint already being present.
    let nested = root.join(".expense-init-2/sub");
    fs::set_permissions(&nested, Permissions::from_mode(0o700)).unwrap();
    for (cwd, dest) in [(nested.as_path(), "out"), (root.as_path(), "alias/sub/out")] {
        let out = cli(
            cwd,
            &[
                "journal", "transfer", dest, SCENARIO, REPORT, "OUTPUT", &hash, "7",
            ],
        );
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert_eq!(out.stderr, b"UNSAFE_JOURNAL\n");
        assert!(fs::read_dir(&nested).unwrap().next().is_none());
    }
    let transfer = |through: &str| {
        let args = [
            "journal", "transfer", "new", SCENARIO, REPORT, "OUTPUT", &hash, through,
        ];
        serde_json::from_slice::<Value>(&success(&area.0, &args)).unwrap()
    };
    assert_eq!(transfer("7")["published"], false);
    let stage = area
        .0
        .join(format!(".expense-transfer-{:x}", Sha256::digest(b"new")));
    let checkpoint = fs::read(stage.join("checkpoint.json")).unwrap();
    protected(&stage, "out", true);
    assert_eq!(fs::read(stage.join("checkpoint.json")).unwrap(), checkpoint);
    let resumed = transfer("10");
    assert_eq!(resumed["resumed_from"], 7);
    assert_eq!(resumed["published"], true);
    assert_eq!(fs::read(store.join("history.json")).unwrap(), frozen);
    let restore = [
        "journal",
        "restore-delta",
        "copy",
        &base,
        &first,
        &delta,
        &second,
    ];
    let restored = success(&root, &restore);
    assert_eq!(restored, success(&root, &["journal", "report", live]));
}
