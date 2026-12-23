//! Rebuild the installed fixture's read-only plan without trusting its plan ID.
//! Re-check the two and three commit records against the same exact input set.
use crate::preview_fixture::{header, texts};
use rentgen_workbench_runtime::{bsl_update::preview, git_binding::correlate_plan};
use serde_json::{json, Value};

fn correlation(report: &Value, plan: &Value, current: bool) -> Option<Value> {
    let mut request = json!({"project_id":report["project_id"],"head":report["head"],
        "base_snapshot":report["base"]["snapshot"]["snapshot_id"],
        "snapshot":report["upstream"]["snapshot"]["snapshot_id"],
        "git_sha256":report["git_sha256"],"base_commit":report["base"]["commit"],
        "tip_commit":report["upstream"]["commit"],"plan_id":plan["plan_id"]});
    if current {
        request["draft_commit"] = report["current"]["commit"].clone();
    }
    correlate_plan(
        request.to_string().as_bytes(),
        report.to_string().as_bytes(),
        plan.to_string().as_bytes(),
    )
    .ok()
}

pub(super) fn verified(page: &Value) -> bool {
    let git = &page["git"];
    let pair = &git["observation"];
    let side = &git["merge"]["observation"];
    if git["working_files"] != 0
        || git["index_unchanged"] != true
        || [git, &git["merge"]].iter().any(|row| {
            ["elapsed_us", "peak_rss_bytes"]
                .iter()
                .any(|k| row[k].as_u64().unwrap_or_default() == 0)
        })
        || pair["schema"] != 1
        || side["schema"] != 2
        || [
            "project_id",
            "head",
            "base",
            "upstream",
            "git_sha256",
            "merge_base",
        ]
        .iter()
        .any(|k| pair[k] != side[k])
        || ["base", "upstream"].iter().any(|s| {
            let row = &pair[s];
            row["snapshot"]["snapshot_id"] != page[s]
                || row["files"] != 2
                || row["git_metadata_files"] != 0
        })
        || pair["head"]["revision"] != 3
        || pair["head"]["source_revision"] != 1
        || pair["base"]["object_format"] != "sha1"
    {
        return false;
    }
    let sources = texts();
    if !super::files::verified(git, &sources) {
        return false;
    }
    let input = header(
        &pair["base"]["snapshot"],
        &pair["head"],
        &side["current"]["proposal_content_id"],
        &sources,
    );
    let Ok(replay) = preview(input.to_string().as_bytes(), sources.concat().as_bytes()) else {
        return false;
    };
    let plan = &replay["plan"];
    replay["module_inputs"] == page["module_inputs"]
        && plan["plan_id"] == page["plan_id"]
        && plan["candidate_sha256"] == page["candidate_sha256"]
        && plan["blocks"] == 1024
        && plan["expected_diff"] == json!({"current":[1],"upstream":[0]})
        && correlation(pair, plan, false).as_ref() == Some(&git["correlation"])
        && correlation(side, plan, true).as_ref() == Some(&git["merge"]["correlation"])
}

#[cfg(test)]
#[test]
fn a_draft_or_another_capture_cannot_substitute_for_a_three_snapshot_run() {
    let mut page = json!({"base":"a".repeat(64),"upstream":"b".repeat(64),
        "candidate_sha256":super::hash(crate::preview_module::module(true,true).as_bytes())});
    synthetic(&mut page);
    assert!(verified(&page));
    let mut missing = page.clone();
    missing["git"].as_object_mut().unwrap().remove("files");
    assert!(!verified(&missing));
    for path in [
        "/git/files/current_snapshot",
        "/git/files/observation/current/snapshot",
        "/git/files/observation/plan/inventory_id",
        "/git/files/correlation/plan_id",
        "/git/files/observation/plan/items/0/path",
        "/git/files/observation/plan/items/0/action",
        "/git/files/observation/tracked_files_verified",
        "/git/files/observation/write_allowed",
        "/git/files/refusals",
        "/git/files/cache_unchanged",
        "/git/files/timing/samples/4/elapsed_us",
        "/git/files/timing/samples/6/evidence_id",
        "/git/files/timing/samples/7/path",
        "/git/files/timing/medians/before/peak_rss_bytes",
        "/git/files/timing/samples/1/peak_rss_bytes",
    ] {
        let mut altered = page.clone();
        *altered.pointer_mut(path).unwrap() = Value::Null;
        assert!(!verified(&altered), "{path}");
    }
}

#[cfg(test)]
fn seal(report: &mut Value) {
    report.as_object_mut().unwrap().remove("evidence_id");
    report["evidence_id"] = json!(super::hash(report.to_string().as_bytes()));
}

#[cfg(test)]
pub(super) fn synthetic(page: &mut Value) {
    let project = "cb9ff9cf-5daa-4669-94a2-d03c7427928a";
    let sources = texts();
    let tree = |name: &str, id: &str| {
        json!({
        "snapshot":{"project_id":project,"snapshot_id":page[name],"manifest_hash":page[name]},
        "commit":id.repeat(40),"tree":"c".repeat(40),"object_format":"sha1",
        "files":2,"git_metadata_files":0,"tree_entries_outside_snapshot":0,
        "tree_entries_outside_layers":0,"source_digest":super::files::source_id(project,
             &sources[if name=="base" {0} else {2}])})
    };
    let base = tree("base", "1");
    let tip = tree("upstream", "2");
    let head =
        json!({"project_id":project,"snapshot":tip["snapshot"],"revision":3,"source_revision":1});
    let input = header(&base["snapshot"], &head, &json!("a".repeat(64)), &sources);
    let replay = preview(input.to_string().as_bytes(), sources.concat().as_bytes()).unwrap();
    let plan = &replay["plan"];
    page["module_inputs"] = replay["module_inputs"].clone();
    page["plan_id"] = plan["plan_id"].clone();
    let mut pair = json!({"schema":1,"scope":"retained-git-base-v1","base":base,"upstream":tip,
        "head":head,"project_id":project,"git_sha256":"a".repeat(64),"merge_base":base["commit"],
        "git_ancestry_verified":true,"vendor_verified":false,"capture_origin_verified":false,
        "full_tree_verified":false,"live_verified":false,"write_allowed":false});
    seal(&mut pair);
    let mut side = pair.clone();
    side["schema"] = json!(2);
    side["scope"] = json!("retained-git-merge-base-v2");
    side["tracked_files_verified"] = json!(true);
    side["current"] = json!({"draft":input["draft"],"proposal_content_id":input["proposal_content_id"],
        "source_ref_sha256":super::hash(input["source_ref"].to_string().as_bytes()),
        "commit":"3".repeat(40),"tree":"d".repeat(40),"files":2,"object_format":"sha1"});
    seal(&mut side);
    page["git"] = json!({"working_files":0,"index_unchanged":true,
        "observation":pair,"elapsed_us":10,"peak_rss_bytes":20,"correlation":correlation(&pair,plan,false).unwrap(),
        "merge":{"observation":side,"elapsed_us":11,"peak_rss_bytes":21,"correlation":correlation(&side,plan,true).unwrap()}});
    super::files::synthetic(&mut page["git"], &sources);
}

#[test]
fn neither_a_resealed_variant_nor_a_reused_link_establishes_the_installed_plan() {
    let mut page = json!({"base":"a".repeat(64),"upstream":"b".repeat(64),
        "candidate_sha256":"7c69fc1a379839716e145020709334c2b1509a340ef83871ed977eed6658d5d6"});
    synthetic(&mut page);
    assert!(verified(&page));
    for (path, bad) in [
        (
            "/current/draft/operation_id",
            json!("11111111-1111-4111-8111-111111111111"),
        ),
        ("/current/draft/revision", json!(2)),
        ("/current/proposal_content_id", json!("8".repeat(64))),
        ("/current/source_ref_sha256", json!("8".repeat(64))),
        ("/current/files", json!(1)),
        ("/upstream/source_digest", json!("9".repeat(64))),
        ("/tracked_files_verified", Value::Bool(false)),
    ] {
        let mut altered = page.clone();
        let side = &mut altered["git"]["merge"]["observation"];
        *side.pointer_mut(path).unwrap() = bad;
        seal(side);
        assert!(!verified(&altered), "{path}");
    }
    let mut changed = page.clone();
    changed["git"]["merge"]["correlation"] = page["git"]["correlation"].clone();
    assert!(!verified(&changed));
    let mut changed = page.clone();
    let other = json!("e".repeat(64));
    changed["plan_id"] = other.clone();
    changed["git"]["correlation"]["plan_id"] = other.clone();
    changed["git"]["merge"]["correlation"]["plan_id"] = other;
    assert!(!verified(&changed));
}
