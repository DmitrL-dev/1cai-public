//! Compare a saved draft and an independently captured third version after
//! all preview reads. The re-created source directory contains only .git.
use super::{
    digest,
    fixture_history::Fixture,
    fs, hex, json,
    preview_fixture::{declaration, DECLARATION, MODULE},
    preview_module::module,
    Path, Value,
};
use rentgen_workbench_runtime::git_binding::{correlate_plan, files};

fn paired(
    inputs: [&[&str]; 2],
    mut call: impl FnMut(&str, &[&str]) -> (u128, u64, Value),
) -> ([Value; 2], Value) {
    let mut reports = [Value::Null, Value::Null];
    let mut samples = Vec::with_capacity(2 * super::TRIALS);
    for trial in 0..super::TRIALS {
        for slot in [trial % 2, 1 - trial % 2] {
            let (elapsed, rss, mut result) = call("snapshot-git-base", inputs[slot]);
            let row = result["git_base"].take();
            assert!(row["tracked_files_verified"] == true && elapsed > 0 && rss > 0);
            if trial == 0 {
                reports[slot] = row;
            } else {
                assert_eq!(reports[slot], row);
            }
            let path = ["before", "after"][slot];
            samples.push(json!({"trial":trial,"path":path,"processes":1,
                "elapsed_us":elapsed,"peak_rss_bytes":rss,"evidence_id":reports[slot]["evidence_id"]}));
        }
    }
    let medians = super::summarize(&samples, &["before", "after"]);
    (
        reports,
        json!({"scope":"saved-draft-and-third-snapshot-v1","samples":samples,"medians":medians}),
    )
}

fn history(root: &Path, git: &str) -> (Fixture, String, String, String) {
    assert!(root.is_absolute() && root.symlink_metadata().unwrap().is_dir());
    let repo = Fixture {
        root: root.join("source"),
        git: git.into(),
    };
    fs::create_dir(&repo.root).unwrap();
    repo.init();
    repo.stage(DECLARATION, declaration().as_bytes());
    repo.stage(MODULE, module(false, false).as_bytes());
    let base = repo.commit(None);
    repo.stage(MODULE, module(true, false).as_bytes());
    let current = repo.commit(Some(&base));
    repo.stage(MODULE, module(false, true).as_bytes());
    let tip = repo.commit(Some(&base));
    repo.finish(&tip);
    assert_ne!(base, tip);
    (repo, base, current, tip)
}

fn unchanged(repo: &Fixture, tip: &str) -> [u8; 32] {
    let mut entries = fs::read_dir(&repo.root).unwrap();
    let item = entries.next().unwrap().unwrap();
    assert!(
        item.file_name() == ".git"
            && item.file_type().unwrap().is_dir()
            && entries.next().is_none()
    );
    assert_eq!(repo.run(&["rev-parse", "HEAD"], &[]), tip);
    digest(&fs::read(repo.root.join(".git/index")).unwrap())
}

pub(super) fn verify(
    root: &Path,
    header: &Value,
    plan: &Value,
    [git, sha]: [String; 2],
    snapshot: &Value,
    mut call: impl FnMut(&str, &[&str]) -> (u128, u64, Value),
    mut denial: impl FnMut(&[&str], &str, &str),
) -> Value {
    assert!(cfg!(target_os = "linux") && Path::new(&git).is_absolute());
    assert_eq!(hex(digest(&fs::read(&git).unwrap())), sha);
    assert!(!root.join("bsl-scan").try_exists().unwrap());
    let (repo, base, current, tip) = history(root, &git);
    let before = unchanged(&repo, &tip);
    let pin = |key: &str| header[key]["snapshot"].as_str().unwrap();
    let mut args = vec![
        "--repository",
        repo.root.to_str().unwrap(),
        "--git-executable",
        git.as_str(),
        "--git-sha256",
        &sha,
        "--base-snapshot",
        pin("base"),
        "--snapshot",
        pin("upstream"),
        "--base-commit",
        &base,
        "--tip-commit",
        &tip,
    ];
    let (elapsed, rss, result) = call("snapshot-git-base", &args);
    let proof = &result["git_base"];
    let mut request = json!({"project_id":header["head"]["project_id"],"head":header["head"],
        "base_snapshot":pin("base"),"snapshot":pin("upstream"),"git_sha256":sha,
        "base_commit":base,"tip_commit":tip,"plan_id":plan["plan_id"]});
    let comparison = correlate_plan(
        request.to_string().as_bytes(),
        proof.to_string().as_bytes(),
        plan.to_string().as_bytes(),
    )
    .unwrap();
    for part in ["base", "upstream"] {
        let row = &proof[part];
        assert!(
            row["files"] == 2
                && row["git_metadata_files"] == 0
                && row["tree_entries_outside_layers"] == 0
                && row["tree_entries_outside_snapshot"] == 0
        );
    }
    assert_eq!(before, unchanged(&repo, &tip));
    let current_id = snapshot["snapshot_id"].as_str().unwrap();
    let mut three = args.clone();
    let selection = |id| {
        [
            "--current-commit",
            current.as_str(),
            "--current-snapshot",
            id,
        ]
    };
    let mut wrong = args.clone();
    wrong.extend(selection(pin("base")));
    three.extend(selection(current_id));
    args.extend([
        "--draft-commit",
        &current,
        "--draft-id",
        header["draft"]["draft_id"].as_str().unwrap(),
        "--revision",
        "1",
    ]);
    let ([merged, report], timing) = paired([&args, &three], &mut call);
    let file_request = json!({"selection":{"project_id":header["head"]["project_id"],"head":header["head"],
        "base_snapshot":pin("base"),"snapshot":pin("upstream"),"git_sha256":sha,
        "base_commit":base,"tip_commit":tip},"current_snapshot":current_id,"current_commit":current});
    let file_link = files::correlate(
        file_request.to_string().as_bytes(),
        report.to_string().as_bytes(),
    )
    .unwrap();
    assert_eq!(report["current"]["snapshot"], *snapshot);
    assert_eq!(
        report["plan"]["counts"],
        json!({"conflict":1,"same_change":0,"take_upstream":0,
        "unchanged":1,"keep_current":0})
    );
    assert_eq!(report["plan"]["items"][0]["path"], MODULE);
    assert_eq!(
        report["plan"]["items"][0]["current"]["sha256"],
        header["draft"]["sha256"]
    );
    for key in ["commit", "tree", "object_format", "files"] {
        assert_eq!(report["current"][key], merged["current"][key]);
    }
    assert_ne!(file_link["plan_id"], plan["plan_id"]);
    denial(&wrong, "profile", "GIT_TREE_MISMATCH");
    denial(&three, "reader", "PROJECT_FORBIDDEN");
    let cursor = format!("{}:128", file_link["plan_id"].as_str().unwrap());
    three.extend(["--plan-cursor", &cursor]);
    denial(&three, "profile", "GIT_PLAN_CURSOR_INVALID");
    request["draft_commit"] = json!(current);
    let link = correlate_plan(
        request.to_string().as_bytes(),
        merged.to_string().as_bytes(),
        plan.to_string().as_bytes(),
    )
    .unwrap();
    assert_eq!(link["scope"], "git-merge-selection-v2");
    assert_eq!(merged["current"]["draft"], header["draft"]);
    for field in ["base", "upstream", "head", "merge_base", "git_sha256"] {
        assert_eq!(proof[field], merged[field]);
        assert_eq!(proof[field], report[field]);
    }
    assert!(call("project-head", &[]).2 == header["head"]);
    assert_eq!(before, unchanged(&repo, &tip));
    assert!(!root.join("bsl-scan").try_exists().unwrap());
    assert_eq!(hex(digest(&fs::read(&git).unwrap())), sha);
    json!({"observation":proof,"correlation":comparison,"index_unchanged":true,
        "merge":{"observation":merged,"correlation":link,
            "elapsed_us":timing["medians"]["before"]["elapsed_us"],
            "peak_rss_bytes":timing["medians"]["before"]["peak_rss_bytes"]},
        "files":{"observation":report,"correlation":file_link,"current_snapshot":snapshot,"timing":timing,
            "refusals":["GIT_TREE_MISMATCH","PROJECT_FORBIDDEN","GIT_PLAN_CURSOR_INVALID"]},
        "working_files":0,"elapsed_us":elapsed,"peak_rss_bytes":rss})
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[test]
fn all_three_trees_are_complete_without_restoring_the_working_files() {
    let path = std::env::temp_dir().join(format!(
        "rentgen-pair-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&path).unwrap();
    struct Owned(std::path::PathBuf);
    impl Drop for Owned {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let _temp = Owned(path.clone());
    let (repo, base, current, tip) = history(&path, "/usr/bin/git");
    let before = unchanged(&repo, &tip);
    for (id, local, incoming) in [
        (&base, false, false),
        (&current, true, false),
        (&tip, false, true),
    ] {
        for (name, bytes) in [
            (MODULE, module(local, incoming)),
            (DECLARATION, declaration()),
        ] {
            let blob = repo.run(&["hash-object", "--stdin"], bytes.as_bytes());
            assert_eq!(repo.run(&["rev-parse", &format!("{id}:{name}")], &[]), blob);
        }
    }
    assert_eq!(repo.run(&["merge-base", &base, &tip], &[]), base);
    assert_eq!(
        repo.run(&["merge-base", "--all", &current, &tip], &[]),
        base
    );
    assert_eq!(unchanged(&repo, &tip), before);
}

#[test]
fn measures_both_orders_and_refuses_drift_even_in_the_last_process() {
    let paths: [&[&str]; 2] = [&["--draft-id"], &["--current-snapshot"]];
    let run = |drift: bool| {
        let mut attempt = 0;
        paired(paths, |name, args| {
            assert_eq!(name, "snapshot-git-base");
            let slot = (attempt / 2 + attempt) % 2;
            assert_eq!(args, paths[slot]);
            attempt += 1;
            (
                attempt as u128 * 100,
                42 + slot as u64,
                json!({"git_base":{
                    "tracked_files_verified":true, "evidence_id":slot,
                    "changed":drift && attempt==super::TRIALS*2
                }}),
            )
        })
    };
    let (reports, timing) = run(false);
    assert_eq!(reports[0]["evidence_id"], 0);
    assert_eq!(reports[1]["evidence_id"], 1);
    assert_eq!(timing["samples"].as_array().unwrap().len(), 12);
    assert_eq!(
        timing["medians"],
        json!({"before":{"elapsed_us":650,"peak_rss_bytes":42},
        "after":{"elapsed_us":650,"peak_rss_bytes":43}})
    );
    assert!(std::panic::catch_unwind(|| run(true)).is_err());
}
