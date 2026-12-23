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
    let [other_plan, other_page, moved, xml, edt, layer] = previous_versions(
        &call,
        &args,
        request.clone(),
        commits,
        field(native, "cache"),
    );
    assert!(call("project-head", &[]) == head);
    let proof = json!({"plan_id":preview["plan_id"],"selection_id":selected["comparison_id"],
        "selection_evidence_id":selected["evidence_id"],"comparison_id":bound["comparison_id"],
        "resolution_id":resolution["plan_id"],"resolution_comparison_id":resolved["comparison_id"],
        "merge_evidence_id":merged["evidence_id"],"merge_comparison_id":merged["comparison_id"],
        "merge_resolution_evidence_id":decision["evidence_id"],"merge_resolution_comparison_id":decision["comparison_id"],
        "file_plan_id":files["plan_id"],"file_evidence_id":files["evidence_id"],
        "common_review_id":common,"form_review_id":form,
        "renamed_plan_id":other_plan,"renamed_evidence_id":other_page,
        "move_review_id":moved,"xml_review_id":xml,"edt_review_id":edt,"layer_review_id":layer,
        "evidence_id":bound["evidence_id"]});
    assert!(
        super::measurements::git_proof_valid(&proof)
            && proof == receipt["phases"]["restart"]["git_proof"],
        "The CLI and editor Git evidence must match"
    );
    proof
}

// Reopen all twelve inputs through the installed module-source command. The
// retained layer IDs are the synthetic repository roots in this fixture.
fn previous_versions(
    call: &impl Fn(&str, &[&str]) -> Value,
    base_args: &[&str],
    mut request: Value,
    commits: &Value,
    cache: &str,
) -> [Value; 6] {
    let snapshot = field(commits, "ancestor_snapshot");
    let ancestor = field(commits, "ancestor_commit");
    let sibling = field(commits, "renamed_commit");
    let mut args = base_args.to_vec();
    for (key, value) in [
        ("--base-snapshot", snapshot),
        ("--base-commit", ancestor),
        ("--current-commit", sibling),
    ] {
        let i = args.iter().position(|k| *k == key).unwrap();
        args[i + 1] = value;
    }
    request["selection"]["base_snapshot"] = json!(snapshot);
    request["selection"]["base_commit"] = json!(ancestor);
    request["current_commit"] = json!(sibling);
    let result = call("snapshot-git-base", &args);
    let page = &result["git_base"];
    let correlate = |q: &Value, r: &Value| {
        git_binding::files::correlate(q.to_string().as_bytes(), r.to_string().as_bytes()).unwrap()
    };
    let plan = correlate(&request, page);
    assert_eq!(
        page["plan"]["counts"],
        json!({"unchanged":6,"same_change":12,"keep_current":0,"take_upstream":0,"conflict":1})
    );
    assert!(page["plan"]["total_paths"] == 19 && plan["next_cursor"].is_null());
    let inspect = |path: &str, descriptor: bool, transfer: bool| {
        let mut flags = args.clone();
        let option = if descriptor {
            "--plan-descriptor"
        } else {
            "--follow-plan-module"
        };
        flags.extend([option, path, "--expect-plan-id", field(&plan, "plan_id")]);
        if transfer {
            flags.extend([
                "--current-module-layer",
                "base",
                "--upstream-module-layer",
                "base",
            ]);
        }
        let observed = call("snapshot-git-base", &flags);
        assert_eq!(observed["git_base"], *page);
        let mut selected = request.clone();
        let mode = if descriptor {
            "descriptor"
        } else {
            "follow_moves"
        };
        selected["module"] = json!({"path":path,"plan_id":plan["plan_id"],(mode):true});
        if transfer {
            selected["module"]["current_layer"] = json!("base");
            selected["module"]["upstream_layer"] = json!("base");
        }
        let checked = correlate(&selected, &observed);
        let review = &checked["module_review"];
        assert!(review["action"] == "same_change" && review["write_allowed"] == false);
        let link = if descriptor {
            let [one] = review["modules"].as_array().unwrap().as_slice() else {
                panic!("Expected exactly one linked module")
            };
            assert!(one["same_bsl"] == true && one["state"] == "same_identity");
            assert!(page["plan"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| v["path"] != one["path"]));
            one
        } else {
            assert_eq!(
                review["state"],
                if transfer {
                    "layer_changed"
                } else {
                    "path_changed"
                }
            );
            assert_eq!(review["layers_match"], !transfer);
            assert_eq!(review["locations"]["base"], path);
            for role in ["current", "upstream"] {
                assert_eq!(
                    review["locations"][role],
                    if transfer {
                        "base/CommonModules/WorkbenchProbe/Ext/Module.bsl"
                    } else {
                        "base/Documents/Order/Forms/Item/Ext/Form/Module.bsl"
                    }
                );
            }
            review
        };
        assert!(
            link["descriptors_match"] == transfer
                && link["objects_match"] == true
                && link["owners_match"] == true
        );
        for role in ["base", "current", "upstream"] {
            let side = &link[role];
            let module = if descriptor {
                field(link, "path")
            } else {
                field(&review["locations"], role)
            };
            let source = call(
                "module-source",
                &[
                    "--snapshot",
                    field(&page[role]["snapshot"], "snapshot_id"),
                    "--semantic-cache",
                    cache,
                    "--path",
                    module,
                ],
            );
            for key in ["identity", "module_input_id"] {
                assert!(!side[key].is_null() && side[key] == source["module_source"][key]);
            }
        }
        review["review_id"].clone()
    };
    [
        plan["plan_id"].clone(),
        plan["evidence_id"].clone(),
        inspect(
            "base/Documents/Order/Forms/Entry/Ext/Form/Module.bsl",
            false,
            false,
        ),
        inspect("addon/Documents/Order.xml", true, false),
        inspect("edt/Catalogs/EdtProducts/EdtProducts.mdo", true, false),
        inspect(
            "addon/CommonModules/WorkbenchProbe/Ext/Module.bsl",
            false,
            true,
        ),
    ]
}
