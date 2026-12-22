//! Reproduce the two registered versions from fixed inputs, after all timed
//! preview reads. The re-created source directory contains only .git.
use super::{
    capture::{declaration, DECLARATION, MODULE},
    digest,
    fixture_history::Fixture,
    fs, hex, json,
    preview_module::module,
    Path, Value,
};
use rentgen_workbench_runtime::git_binding::correlate_plan;

fn history(root: &Path, git: &str) -> (Fixture, String, String) {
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
    repo.stage(MODULE, module(false, true).as_bytes());
    let tip = repo.commit(Some(&base));
    repo.finish(&tip);
    assert_ne!(base, tip);
    (repo, base, tip)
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
    mut call: impl FnMut(&str, &[&str]) -> (u128, u64, Value),
) -> Value {
    assert!(cfg!(target_os = "linux") && Path::new(&git).is_absolute());
    assert_eq!(hex(digest(&fs::read(&git).unwrap())), sha);
    assert!(!root.join("bsl-scan").try_exists().unwrap());
    let (repo, base, tip) = history(root, &git);
    let before = unchanged(&repo, &tip);
    let pin = |key: &str| header[key]["snapshot"].as_str().unwrap();
    let (elapsed, rss, result) = call(
        "snapshot-git-base",
        &[
            "--repository",
            repo.root.to_str().unwrap(),
            "--git-executable",
            &git,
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
        ],
    );
    let proof = &result["git_base"];
    let request = json!({"project_id":header["head"]["project_id"],"head":header["head"],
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
    assert!(call("project-head", &[]).2 == header["head"]);
    assert_eq!(before, unchanged(&repo, &tip));
    assert!(!root.join("bsl-scan").try_exists().unwrap());
    assert_eq!(hex(digest(&fs::read(&git).unwrap())), sha);
    json!({"observation":proof,"correlation":comparison,"index_unchanged":true,
        "working_files":0,"elapsed_us":elapsed,"peak_rss_bytes":rss})
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[test]
fn both_trees_are_complete_without_restoring_the_working_files() {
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
    let (repo, base, tip) = history(&path, "/usr/bin/git");
    let before = unchanged(&repo, &tip);
    for (id, incoming) in [(&base, false), (&tip, true)] {
        for (name, bytes) in [
            (MODULE, module(false, incoming)),
            (DECLARATION, declaration()),
        ] {
            let blob = repo.run(&["hash-object", "--stdin"], bytes.as_bytes());
            assert_eq!(repo.run(&["rev-parse", &format!("{id}:{name}")], &[]), blob);
        }
    }
    assert_eq!(repo.run(&["merge-base", &base, &tip], &[]), base);
    assert_eq!(unchanged(&repo, &tip), before);
}
