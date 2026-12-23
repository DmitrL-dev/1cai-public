//! Independently replay the selection, BSL preview and conflict resolution
//! using fresh processes of the installed CLI, after cache measurements.
use super::{field, replay_input, sha, Path, STANDARD};
use base64::Engine;
use rentgen_workbench_runtime::{bsl_update, git_binding};
use serde_json::{json, Value};

fn plan(base: &Value, upstream: &Value, draft: &Value, head: &Value, original: &str) -> Value {
    let receipt = &draft["receipt"];
    let replacement = &draft["proposal"]["replacement"];
    let (current, expected) = match receipt["revision"].as_u64() {
        Some(1) => {
            let current = original.replace("Value = 10;", "Value = 11;");
            let merged = current.replace("Return 20;", "Return 21;");
            (current, merged)
        }
        Some(2) => {
            let edit = original.replace("Value = 10;", "Value = 12;");
            (
                edit.replace("Return 20;", "Return 90;"),
                edit.replace("Return 20;", "Return 21;"),
            )
        }
        _ => panic!("Unexpected draft revision"),
    };
    let incoming = original.replace("Return 20;", "Return 21;");
    let raw = |page: &Value| STANDARD.decode(field(&page["source"], "data")).unwrap();
    let before = raw(base);
    let after = raw(upstream);
    assert!(before == original.as_bytes() && after == incoming.as_bytes());
    let header = json!({
        "base":base["identity"],"upstream":upstream["identity"],"head":head,
        "source_ref":base["source"]["ref"],"upstream_ref":upstream["source"]["ref"],
        "draft":{"draft_id":receipt["draft_id"],"revision":receipt["revision"],
            "operation_id":receipt["operation_id"],"sha256":replacement["raw_sha256"]},
        "proposal_content_id":receipt["proposal_content_id"],"sizes":[before.len(),current.len(),after.len()]
    });
    let blocks = [before.as_slice(), current.as_bytes(), after.as_slice()].concat();
    let header = serde_json::to_vec(&header).unwrap();
    let mut answer = bsl_update::preview(&header, &blocks).unwrap();
    if receipt["revision"] == 2 {
        assert!(
            answer["plan"]["status"] == "conflict"
                && answer["plan"]["conflicts"][0]["name"] == "Amount"
        );
        let request = json!({"schema":1,"conflict_plan_id":answer["plan"]["plan_id"],
                           "choices":[{"index":0,"side":"upstream"}]});
        answer =
            bsl_update::resolve(&header, &blocks, &serde_json::to_vec(&request).unwrap()).unwrap();
        assert!(answer["plan"]["resolution"] == request);
    }
    let inputs = json!({"base":replay_input(base,None),"upstream":replay_input(upstream,None),
        "draft":replay_input(base,Some((draft,&current)))});
    assert!(
        super::measurements::module_inputs_valid(&inputs)
            && answer["module_inputs"] == inputs
            && answer["candidate"] == expected
            && answer["plan"]["expected_diff"] == json!({"current":[1],"upstream":[0]})
            && answer["plan"]["status"] == "preview"
            && answer["plan"]["write_allowed"] == false
            && answer["plan"]["ancestry_verified"] == false
    );
    answer["plan"].clone()
}

pub fn verify(
    profile: &Value,
    scenario: &Value,
    pair: &Value,
    receipt: &Value,
    launcher: &impl Fn(&str, &[&str]) -> Value,
) -> Value {
    let project = field(profile, "project_id");
    let native = &profile["semantic"];
    let git = &native["git_base"];
    assert!(
        git["sha256"] == receipt["artifact_bindings"]["git_sha256"]
            && sha(Path::new(field(git, "executable"))) == git["sha256"]
    );
    let call = |name: &str, extra: &[&str]| {
        let mut args = vec![
            field(profile, "python"),
            "-I",
            "-B",
            "-X",
            "utf8",
            "-m",
            "rentgen_core",
            name,
            "--registry",
            field(profile, "registry"),
            "--project",
            project,
        ];
        if matches!(name, "snapshot-git-base" | "module-source") {
            args.extend([
                "--semantic-module",
                field(native, "module"),
                "--semantic-sha256",
                field(native, "sha256"),
            ]);
        }
        args.extend_from_slice(extra);
        let mut value = launcher("measure", &args);
        value["payload"]["result"].take()
    };
    let head = call("project-head", &[]);
    let (old, middle, tip) = (
        field(&pair["snapshot"], "snapshot_id"),
        field(&pair["newer_head"]["snapshot"], "snapshot_id"),
        field(&head["snapshot"], "snapshot_id"),
    );
    assert!(old != middle && old != tip && middle != tip);
    let module = |snapshot| {
        let mut page = call(
            "module-source",
            &[
                "--snapshot",
                snapshot,
                "--semantic-cache",
                field(native, "cache"),
                "--path",
                "base/CommonModules/WorkbenchProbe/Ext/Module.bsl",
            ],
        );
        page["module_source"].take()
    };
    let base = module(old);
    let upstream = module(tip);
    assert!(base["source"]["ref"] == scenario["update_ref"]);
    let [preview, resolution] = [0usize, 1].map(|i| {
        let saved = &pair["updates"][i];
        let number = i + 1;
        let draft = call(
            "draft-get",
            &[
                "--draft-id",
                field(saved, "draft_id"),
                "--revision",
                &number.to_string(),
            ],
        );
        assert!(draft["receipt"] == *saved && saved["revision"] == number);
        plan(
            &base,
            &upstream,
            &draft,
            &head,
            field(scenario, "update_base"),
        )
    });
    let commits = &scenario["git"];
    let tip_commit = field(commits, "tip_commit");
    let check = |pin: &str, key: &str, selected: &Value, side: Option<&str>| {
        let first = field(commits, key);
        let mut args = vec![
            "--base-snapshot",
            pin,
            "--snapshot",
            tip,
            "--base-commit",
            first,
            "--tip-commit",
            tip_commit,
            "--repository",
            field(git, "repository"),
            "--git-executable",
            field(git, "executable"),
            "--git-sha256",
            field(git, "sha256"),
        ];
        let mut request = json!({"project_id":project,"head":head,"base_snapshot":pin,"snapshot":tip,
            "git_sha256":git["sha256"],"base_commit":first,"tip_commit":tip_commit,"plan_id":selected["plan_id"]});
        let revision;
        if let Some(name) = side {
            let commit = field(commits, name);
            let draft = &selected["inputs"]["draft"];
            revision = draft["revision"].as_u64().unwrap().to_string();
            args.extend([
                "--draft-commit",
                commit,
                "--draft-id",
                field(draft, "draft_id"),
                "--revision",
                &revision,
            ]);
            request["draft_commit"] = json!(commit);
        }
        let probe = call("snapshot-git-base", &args);
        let observation = &probe["git_base"];
        for key in ["base", "upstream"] {
            let row = &observation[key];
            assert!(
                row["files"] == 14
                    && row["git_metadata_files"] == 0
                    && row["tree_entries_outside_snapshot"] == 0
                    && row["tree_entries_outside_layers"] == 0
            );
        }
        let plan_bytes = if selected.is_null() {
            Vec::new()
        } else {
            serde_json::to_vec(selected).unwrap()
        };
        git_binding::correlate_plan(
            &serde_json::to_vec(&request).unwrap(),
            &serde_json::to_vec(observation).unwrap(),
            &plan_bytes,
        )
        .unwrap()
    };
    let selected = check(middle, "intermediate_commit", &Value::Null, None);
    let bound = check(old, "base_commit", &preview, None);
    let resolved = check(old, "base_commit", &resolution, None);
    assert_eq!(bound["evidence_id"], resolved["evidence_id"]);
    let merged = check(old, "base_commit", &preview, Some("preview_commit"));
    let decision = check(old, "base_commit", &resolution, Some("resolution_commit"));
    assert_ne!(merged["evidence_id"], decision["evidence_id"]);
    let local = field(commits, "current_commit");
    let first = field(commits, "base_commit");
    let args = [
        "--base-snapshot",
        old,
        "--current-snapshot",
        middle,
        "--snapshot",
        tip,
        "--base-commit",
        first,
        "--current-commit",
        local,
        "--tip-commit",
        tip_commit,
        "--repository",
        field(git, "repository"),
        "--git-executable",
        field(git, "executable"),
        "--git-sha256",
        field(git, "sha256"),
    ];
    let replay = call("snapshot-git-base", &args);
    let report = &replay["git_base"];
    let request = json!({"selection":{"project_id":project,"head":head,"base_snapshot":old,"snapshot":tip,
        "git_sha256":git["sha256"],"base_commit":first,"tip_commit":tip_commit},
        "current_snapshot":middle,"current_commit":local});
    let files = git_binding::files::correlate(
        request.to_string().as_bytes(),
        report.to_string().as_bytes(),
    )
    .unwrap();
    assert!(["base", "current", "upstream"]
        .iter()
        .all(|side| report[side]["files"] == 14));
    assert_eq!(
        report["plan"]["counts"],
        json!({"unchanged":12,"same_change":1,
        "keep_current":0,"take_upstream":1,"conflict":0})
    );
    assert!(files["next_cursor"].is_null() && files["items"].as_array().unwrap().len() == 2);
    let inspect = |path: &str| {
        let mut flags = args.to_vec();
        let plan_id = field(&files, "plan_id");
        flags.extend(["--plan-module", path, "--expect-plan-id", plan_id]);
        let inspected = call("snapshot-git-base", &flags);
        assert_eq!(inspected["git_base"], *report);
        let mut choice = request.clone();
        choice["module"] = json!({"path":path,"plan_id":plan_id});
        let view = git_binding::files::correlate(
            choice.to_string().as_bytes(),
            inspected.to_string().as_bytes(),
        )
        .unwrap();
        let check = &view["module_review"];
        assert!(check["state"] == "same_identity" && check["descriptors_match"] == true);
        // Reopen the same pins through a separate CLI contract and process.
        for (role, pin) in [("base", old), ("current", middle), ("upstream", tip)] {
            let page = call(
                "module-source",
                &[
                    "--snapshot",
                    pin,
                    "--semantic-cache",
                    field(native, "cache"),
                    "--path",
                    path,
                ],
            );
            for key in ["identity", "module_input_id"] {
                assert!(!page["module_source"][key].is_null());
                assert_eq!(check[role][key], page["module_source"][key]);
            }
        }
        check["review_id"].clone()
    };
    let common = inspect("base/CommonModules/WorkbenchProbe/Ext/Module.bsl");
    let form = inspect("base/Documents/Order/Forms/Item/Ext/Form/Module.bsl");
    assert!(call("project-head", &[]) == head);
    let proof = json!({"plan_id":preview["plan_id"],"selection_id":selected["comparison_id"],
        "selection_evidence_id":selected["evidence_id"],"comparison_id":bound["comparison_id"],
        "resolution_id":resolution["plan_id"],"resolution_comparison_id":resolved["comparison_id"],
        "merge_evidence_id":merged["evidence_id"],"merge_comparison_id":merged["comparison_id"],
        "merge_resolution_evidence_id":decision["evidence_id"],"merge_resolution_comparison_id":decision["comparison_id"],
        "file_plan_id":files["plan_id"],"file_evidence_id":files["evidence_id"],
        "common_review_id":common,"form_review_id":form,
        "evidence_id":bound["evidence_id"]});
    assert!(
        super::measurements::git_proof_valid(&proof)
            && proof == receipt["phases"]["restart"]["git_proof"],
        "The CLI and editor Git evidence must match"
    );
    proof
}
