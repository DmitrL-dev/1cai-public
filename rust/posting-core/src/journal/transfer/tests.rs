use super::*;
use crate::journal::tests::Case;
use rentgen_posting_core::transfer::plan;
use std::os::unix::fs::symlink;
use std::process::Command;
use std::sync::Barrier;

const INPUT: &[u8] = include_bytes!("../../../fixtures/expense.json");
const OBSERVED: &[u8] = include_bytes!("../../../fixtures/expected.json");
const TEMP: &str = ".expense-init-123-127";

fn workspace() -> (Case, File, Plan) {
    let case = Case::create();
    let parent = directory(case.store().parent().unwrap()).unwrap();
    (case, parent, plan(INPUT, OBSERVED, "MOVE1").unwrap())
}

fn path(parent: &File, name: &OsStr) -> PathBuf {
    pinned(parent).join(format!(".expense-transfer-{}", digest(name.as_bytes())))
}

#[test]
fn accepts_empty_and_maximum_length_transfers() {
    let case = Case::create();
    let parent = directory(case.store().parent().unwrap()).unwrap();
    let mut scenario = replay(INPUT).unwrap().scenario;
    let post = scenario.commands[0].clone();
    for through in [0, 64] {
        scenario.commands = vec![post.clone(); through];
        let input = serde_json::to_vec(&scenario).unwrap();
        let report = serde_json::to_vec(&replay(&input).unwrap()).unwrap();
        let plan = plan(&input, &report, "LIMIT").unwrap();
        let name = OsString::from(format!("length-{through}"));
        let stage = advance(&parent, &name, &plan, &input, through).unwrap();
        assert_eq!(stage.resumed_from, 0);
        assert_eq!(stage.history.entries.len(), through);
        assert_eq!(stage.history.report().unwrap().scenario, scenario);
        stage.arm(OsStr::new(TEMP), &digest(b"marker\n")).unwrap();
        drop(stage);
        let complete = completed(&parent, &name, &plan, &input).unwrap();
        assert_eq!(complete.resumed_from, through);
        assert_eq!(
            complete.intent().unwrap(),
            Some((OsString::from(TEMP), digest(b"marker\n")))
        );
    }
}

#[test]
fn completion_never_creates_repairs_or_advances_an_incomplete_stage() {
    let (_case, parent, plan) = workspace();
    let name = OsStr::new("new");
    let dir = path(&parent, name);
    let checkpoint = dir.join(CHECKPOINT);
    let publication = dir.join(PUBLICATION);
    let refuse = || {
        assert!(matches!(
            completed(&parent, name, &plan, INPUT),
            Err(CONFLICT)
        ))
    };
    refuse();
    assert!(!dir.exists());
    let stage = advance(&parent, name, &plan, INPUT, 3).unwrap();
    let marker = digest(b"marker\n");
    assert_eq!(stage.intent(), Ok(None));
    assert_eq!(stage.arm(OsStr::new(TEMP), &marker), Err(CONFLICT));
    let original = fs::read(&checkpoint).unwrap();
    drop(stage);
    refuse();
    assert!(!publication.exists());
    let bytes = record_bytes(&Publication {
        schema: PUBLICATION_SCHEMA.into(),
        plan_sha256: plan.digest().unwrap(),
        checkpoint_sha256: digest(&original),
        temporary_name: TEMP.into(),
        marker_sha256: marker.clone(),
    })
    .unwrap();
    fs::write(&publication, &bytes).unwrap();
    fs::set_permissions(&publication, fs::Permissions::from_mode(0o600)).unwrap();
    refuse();
    assert!(matches!(
        advance(&parent, name, &plan, INPUT, 10),
        Err(CONFLICT)
    ));
    assert_eq!(fs::read(&checkpoint).unwrap(), original);
    assert_eq!(fs::read(&publication).unwrap(), bytes);
    fs::remove_file(&publication).unwrap();
    drop(advance(&parent, name, &plan, INPUT, 10).unwrap());
    refuse();
    assert!(!publication.exists());
    let stage = advance(&parent, name, &plan, INPUT, 10).unwrap();
    stage.arm(OsStr::new(TEMP), &marker).unwrap();
    drop(stage);
    let armed = fs::read(&publication).unwrap();
    fs::remove_file(&checkpoint).unwrap();
    refuse();
    assert!(!checkpoint.exists());
    assert_eq!(fs::read(&publication).unwrap(), armed);
}

#[test]
fn publication_requires_canonical_names_and_digests_and_cannot_be_replaced() {
    let (_case, parent, plan) = workspace();
    let name = OsStr::new("new");
    let dir = path(&parent, name);
    let file = dir.join(PUBLICATION);
    let tmp = OsStr::new(TEMP);
    let marker = digest(b"marker\n");
    let stage = advance(&parent, name, &plan, INPUT, 10).unwrap();
    for bad in [
        "",
        "other",
        ".expense-init-0-0",
        ".expense-init-01-0",
        ".expense-init-1-00",
        ".expense-init-1-128",
        ".expense-init-1-0/",
        ".expense-init-+1-2",
        ".expense-init-4294967296-0",
    ] {
        assert_eq!(stage.arm(OsStr::new(bad), &marker), Err(CONFLICT));
    }
    assert_eq!(
        stage.arm(OsStr::from_bytes(b".expense-init-1-\xff"), &marker),
        Err(CONFLICT)
    );
    for bad in [
        marker.to_uppercase(),
        marker[..63].to_owned(),
        "g".repeat(64),
    ] {
        assert_eq!(stage.arm(tmp, &bad), Err(CONFLICT));
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    stage.arm(tmp, &marker).unwrap();
    let pinned_file = File::open(&file).unwrap();
    assert_eq!(pinned_file.metadata().unwrap().mode() & 0o7777, 0o600);
    let pin = plan.digest().unwrap();
    let checkpoint = digest(&fs::read(dir.join(CHECKPOINT)).unwrap());
    let expected = format!(
        "{{\"schema\":\"rentgen.expense.publication/1\",\"plan_sha256\":\"{pin}\",\
         \"checkpoint_sha256\":\"{checkpoint}\",\"temporary_name\":\"{TEMP}\",\"marker_sha256\":\"{marker}\"}}\n"
    );
    assert_eq!(fs::read(&file).unwrap(), expected.as_bytes());
    assert_eq!(stage.arm(tmp, &marker), Err(CONFLICT));
    drop(stage);
    let resumed = advance(&parent, name, &plan, INPUT, 10).unwrap();
    assert_eq!(resumed.intent(), Ok(Some((tmp.to_owned(), marker.clone()))));
    assert_eq!(
        resumed.arm(OsStr::new(".expense-init-1-0"), &digest(b"other")),
        Err(CONFLICT)
    );
    assert!(same_file(&file, &pinned_file));
    fs::write(&file, expected.replace(&marker, &digest(b"other"))).unwrap();
    assert_eq!(resumed.intent(), Err(CONFLICT));
    fs::write(&file, &expected).unwrap();
    let alias = pinned(&parent).join("alias");
    fs::rename(&file, &alias).unwrap();
    fs::copy(&alias, &file).unwrap();
    assert_eq!(resumed.intent(), Err(CONFLICT));
    assert_eq!(resumed.confirm(&parent, name), Err(CONFLICT));
}

#[test]
fn zero_prefix_pins_the_plan_and_resuming_never_rewrites_or_regresses_it() {
    let (_case, parent, first) = workspace();
    let name = OsStr::from_bytes(b"stock-\xff");
    let dir = path(&parent, name);
    let file = dir.join(CHECKPOINT);
    assert!(matches!(
        advance(&parent, name, &first, INPUT, 11),
        Err("INVALID_STEP")
    ));
    assert!(!dir.exists());
    let zero = advance(&parent, name, &first, INPUT, 0).unwrap();
    assert!(zero.history.entries.is_empty());
    assert_eq!(fs::metadata(&dir).unwrap().mode() & 0o7777, 0o700);
    assert_eq!(fs::metadata(&file).unwrap().mode() & 0o7777, 0o600);
    assert!(matches!(
        directory(&dir).unwrap().try_lock(),
        Err(TryLockError::WouldBlock)
    ));
    drop(zero);
    let other = plan(INPUT, OBSERVED, "MOVE2").unwrap();
    assert!(matches!(
        advance(&parent, name, &other, INPUT, 3),
        Err(CONFLICT)
    ));
    let partial = advance(&parent, name, &first, INPUT, 3).unwrap();
    assert_eq!(partial.resumed_from, 0);
    assert_eq!(partial.history, first.prefix(INPUT, 3).unwrap());
    let pinned_file = File::open(&file).unwrap();
    drop(partial);
    assert!(matches!(
        advance(&parent, name, &first, INPUT, 2),
        Err(CONFLICT)
    ));
    let repeat = advance(&parent, name, &first, INPUT, 3).unwrap();
    assert_eq!(repeat.resumed_from, 3);
    assert!(same_file(&file, &pinned_file));
    drop(repeat);
    let full = advance(&parent, name, &first, INPUT, first.steps()).unwrap();
    assert_eq!(full.resumed_from, 3);
    assert_eq!(full.history, first.prefix(INPUT, 10).unwrap());
    assert!(!same_file(&file, &pinned_file));
    assert!(!dir.join("history.json").exists() && !dir.join("access.json").exists());
    assert!(!pinned(&parent).join(name).exists());
}

#[test]
fn simultaneous_creators_serialize_and_a_late_creator_cannot_replace_the_winner() {
    let (_case, parent, plan) = workspace();
    let name = OsStr::new("new");
    let start = Barrier::new(2);
    let mut from = std::thread::scope(|scope| {
        let run = || {
            start.wait();
            advance(&parent, name, &plan, INPUT, 10)
                .unwrap()
                .resumed_from
        };
        let a = scope.spawn(run);
        let b = scope.spawn(run);
        [a.join().unwrap(), b.join().unwrap()]
    });
    from.sort();
    assert_eq!(from, [0, 10]);
    // Deterministically cover publication losing the race after the absence
    // check, even if the scheduler let the first thread finish immediately.
    let dir = path(&parent, name);
    let file = File::open(dir.join(CHECKPOINT)).unwrap();
    let zero = canonical(
        &parent,
        &destination(name).unwrap(),
        &plan.digest().unwrap(),
        &plan.prefix(INPUT, 0).unwrap(),
    )
    .unwrap();
    assert!(initialize(&parent, dir.file_name().unwrap(), &zero)
        .unwrap()
        .is_none());
    assert!(same_file(&dir.join(CHECKPOINT), &file));
}

#[test]
fn foreign_directories_links_and_live_files_are_not_adopted_or_deleted() {
    let (case, parent, plan) = workspace();
    let name = OsStr::new("new");
    let dir = path(&parent, name);
    let file = dir.join(CHECKPOINT);
    let refuse = || {
        assert!(matches!(
            advance(&parent, name, &plan, INPUT, 4),
            Err(CONFLICT)
        ));
    };
    symlink(case.store(), &dir).unwrap();
    refuse();
    assert!(dir.is_symlink());
    fs::remove_file(&dir).unwrap();
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    refuse();
    fs::remove_dir(&dir).unwrap();
    drop(advance(&parent, name, &plan, INPUT, 2).unwrap());
    let original = fs::read(&file).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o750)).unwrap();
    refuse();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    refuse();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    for extra in [
        "history.json",
        "access.json",
        "foreign",
        ".pending-transfer-1-0",
    ] {
        let extra = dir.join(extra);
        symlink(&file, &extra).unwrap();
        refuse();
        assert!(extra.is_symlink());
        fs::remove_file(extra).unwrap();
    }
    let alias = pinned(&parent).join("alias");
    fs::hard_link(&file, &alias).unwrap();
    refuse();
    fs::remove_file(&alias).unwrap();
    fs::rename(&file, &alias).unwrap();
    symlink(&alias, &file).unwrap();
    refuse();
    assert!(file.is_symlink());
    assert_eq!(fs::read(&alias).unwrap(), original);
}

#[test]
fn copying_a_checkpoint_to_another_parent_under_the_same_name_is_a_conflict() {
    let (_case, parent, plan) = workspace();
    let other = Case::create();
    let second = directory(other.store().parent().unwrap()).unwrap();
    let name = OsStr::new("new");
    drop(advance(&parent, name, &plan, INPUT, 2).unwrap());
    let dir = path(&second, name);
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let original = path(&parent, name).join(CHECKPOINT);
    let copied = dir.join(CHECKPOINT);
    fs::copy(&original, &copied).unwrap();
    assert!(matches!(
        advance(&second, name, &plan, INPUT, 3),
        Err(CONFLICT)
    ));
    assert_eq!(fs::read(&copied).unwrap(), fs::read(&original).unwrap());
    assert_eq!(
        advance(&parent, name, &plan, INPUT, 3)
            .unwrap()
            .resumed_from,
        2
    );
}

#[test]
fn canonical_bytes_command_ids_destination_and_both_inodes_are_required() {
    let (_case, parent, plan) = workspace();
    let name = OsStr::new("new");
    let dir = path(&parent, name);
    let file = dir.join(CHECKPOINT);
    let stage = advance(&parent, name, &plan, INPUT, 3).unwrap();
    let original = fs::read(&file).unwrap();
    let other = path(&parent, OsStr::new("other"));
    fs::rename(&dir, &other).unwrap();
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    fs::copy(other.join(CHECKPOINT), &file).unwrap();
    assert_eq!(stage.confirm(&parent, name), Err(CONFLICT));
    fs::remove_file(&file).unwrap();
    fs::remove_dir(&dir).unwrap();
    fs::rename(&other, &dir).unwrap();
    stage.confirm(&parent, name).unwrap();
    fs::rename(&file, &other).unwrap();
    fs::copy(&other, &file).unwrap();
    assert_eq!(stage.confirm(&parent, name), Err(CONFLICT));
    drop(stage);

    let tag = plan.digest().unwrap();
    let target = destination(name).unwrap();
    let mut changed = plan.prefix(INPUT, 3).unwrap();
    changed.entries[0].request_id = "DIFFERENT".into();
    // A replay still produces exactly the same ledger, but its retry keys differ.
    assert!(changed.report().is_ok());
    for bad in [
        canonical(&parent, &target, &tag, &changed).unwrap(),
        canonical(
            &parent,
            &digest(b"other"),
            &tag,
            &plan.prefix(INPUT, 3).unwrap(),
        )
        .unwrap(),
        [original.as_slice(), b" "].concat(),
    ] {
        fs::write(&file, &bad).unwrap();
        assert!(matches!(
            advance(&parent, name, &plan, INPUT, 4),
            Err(CONFLICT)
        ));
        assert_eq!(fs::read(&file).unwrap(), bad);
    }
}

#[test]
fn publication_rejects_corruption_links_detachment_and_special_modes() {
    let (_case, parent, plan) = workspace();
    let name = OsStr::new("new");
    let dir = path(&parent, name);
    let file = dir.join(PUBLICATION);
    let marker = digest(b"marker\n");
    parent
        .set_permissions(fs::Permissions::from_mode(0o1700))
        .unwrap();
    assert!(matches!(
        advance(&parent, name, &plan, INPUT, 10),
        Err(UNSAFE)
    ));
    assert!(!dir.exists());
    parent
        .set_permissions(fs::Permissions::from_mode(0o700))
        .unwrap();
    let stage = advance(&parent, name, &plan, INPUT, 10).unwrap();
    let alias = pinned(&parent).join("other");
    fs::rename(&dir, &alias).unwrap();
    assert_eq!(stage.arm(OsStr::new(TEMP), &marker), Err(CONFLICT));
    assert!(!alias.join(PUBLICATION).exists());
    fs::rename(&alias, &dir).unwrap();
    stage.arm(OsStr::new(TEMP), &marker).unwrap();
    parent
        .set_permissions(fs::Permissions::from_mode(0o1700))
        .unwrap();
    assert_eq!(stage.intent(), Err(UNSAFE));
    parent
        .set_permissions(fs::Permissions::from_mode(0o700))
        .unwrap();
    drop(stage);
    let refuse = || {
        assert!(matches!(
            completed(&parent, name, &plan, INPUT),
            Err(CONFLICT)
        ))
    };
    let raw = fs::read_to_string(&file).unwrap();
    let wrong = digest(b"other");
    for bad in [
        raw.replace(PUBLICATION_SCHEMA, "other"),
        raw.replace(&plan.digest().unwrap(), &wrong),
        raw.replace(&digest(&fs::read(dir.join(CHECKPOINT)).unwrap()), &wrong),
        raw.replace(TEMP, ".expense-init-1-128"),
        raw.replace(&marker, "invalid"),
        raw.replace('{', "{\"extra\":true,"),
        raw.replace('{', "{\"temporary_name\":\".expense-init-1-0\","),
        raw.trim_end().to_owned(),
        format!("{raw} "),
    ] {
        fs::write(&file, &bad).unwrap();
        refuse();
        assert_eq!(fs::read_to_string(&file).unwrap(), bad);
    }
    fs::write(&file, &raw).unwrap();
    for (path, mode) in [(&dir, 0o700), (&file, 0o600)] {
        fs::set_permissions(path, fs::Permissions::from_mode(mode | 0o1000)).unwrap();
        refuse();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }
    for extra in ["history.json", "extra", ".pending-transfer-01-0"] {
        let extra = dir.join(extra);
        fs::write(&extra, b"x").unwrap();
        fs::set_permissions(&extra, fs::Permissions::from_mode(0o600)).unwrap();
        refuse();
        assert_eq!(fs::read(&extra).unwrap(), b"x");
        fs::remove_file(extra).unwrap();
    }
    fs::hard_link(&file, &alias).unwrap();
    refuse();
    fs::remove_file(&alias).unwrap();
    fs::rename(&file, &alias).unwrap();
    symlink(&alias, &file).unwrap();
    refuse();
    assert!(file.is_symlink());
    assert_eq!(fs::read_to_string(&alias).unwrap(), raw);
}

#[test]
fn interrupted_publication() {
    let name = OsStr::new("new");
    let tmp = OsStr::new(TEMP);
    let marker = digest(b"marker\n");
    if std::env::var_os("RENTGEN_EXPENSE_TEST_STAGE").is_some() {
        let parent = directory(Path::new(".")).unwrap();
        let plan = plan(INPUT, OBSERVED, "MOVE1").unwrap();
        let stage = advance(&parent, name, &plan, INPUT, 10).unwrap();
        stage.arm(tmp, &marker).unwrap();
        panic!("missing publication interruption");
    }
    for (point, armed) in [
        ("publication-prepared", false),
        ("publication-renamed", true),
    ] {
        let (case, parent, plan) = workspace();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "journal::transfer::tests::interrupted_publication",
            ])
            .current_dir(case.store().parent().unwrap())
            .env("RENTGEN_EXPENSE_TEST_STAGE", point)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(71));
        let resumed = advance(&parent, name, &plan, INPUT, 10).unwrap();
        assert_eq!(resumed.resumed_from, 10);
        assert_eq!(
            resumed.intent().unwrap(),
            armed.then(|| (tmp.to_owned(), marker.clone()))
        );
        if !armed {
            resumed.arm(tmp, &marker).unwrap();
        }
        assert_eq!(resumed.arm(tmp, &marker), Err(CONFLICT));
    }
}

#[test]
fn interrupted_progress() {
    let name = OsStr::new("new");
    if std::env::var_os("RENTGEN_EXPENSE_TEST_STAGE").is_some() {
        let parent = directory(Path::new(".")).unwrap();
        let plan = plan(INPUT, OBSERVED, "MOVE1").unwrap();
        let _ = advance(&parent, name, &plan, INPUT, 4).unwrap();
        panic!("missing checkpoint interruption");
    }
    for (point, expected) in [("transfer-prepared", 2), ("transfer-renamed", 3)] {
        let (case, parent, plan) = workspace();
        drop(advance(&parent, name, &plan, INPUT, 2).unwrap());
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "journal::transfer::tests::interrupted_progress"])
            .current_dir(case.store().parent().unwrap())
            .env("RENTGEN_EXPENSE_TEST_STAGE", point)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(71));
        let resumed = advance(&parent, name, &plan, INPUT, 4).unwrap();
        assert_eq!(resumed.resumed_from, expected);
        assert_eq!(resumed.history, plan.prefix(INPUT, 4).unwrap());
    }
}
