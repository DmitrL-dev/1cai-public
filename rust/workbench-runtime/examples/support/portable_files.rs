//! Replay the exact two-file, three-snapshot Linux fixture. A BSL merge
//! can be clean while a comparison at file granularity reports a conflict.
use super::{hash, samples_valid};
use crate::preview_fixture::{declaration, DECLARATION, MODULE};
use rentgen_workbench_runtime::git_binding::files;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

// Reproduce the v1 source document for this *one* pristine Designer fixture.
// Source and state are siblings, so no subtree is excluded. This also binds
// the unchanged declaration, the layer root and the module's UTF-8 BOM.
pub(super) fn source_id(project: &str, text: &str) -> String {
    let entry = |name: &str, raw: &str, encoding: &str| {
        json!({
        "layer_id":"base","relative_path":name,"raw_sha256":hash(raw.as_bytes()),
        "size_bytes":raw.len(),"encoding":encoding})
    };
    let doc = json!({"format_version":1,"project_id":project,"excluded_state_subtrees":[],
        "layers":[{"layer_id":"base","configuration_uuid":null,"identity_status":"unresolved",
            "kind":"base","ordinal":0,"root_relative_path":".","source_format":"designer_xml"}],
        "entries":[entry(DECLARATION,&declaration(),"utf-8"),entry(MODULE,text,"utf-8-sig")]});
    hash(doc.to_string().as_bytes())
}

#[test]
fn manifest_matches_the_installed_capture_on_b7954af() {
    // Linux 3.11, run 51229445714, preview-pairs.json (two retained sides).
    let project = "1b8a947c-e9d8-4f03-a9ba-039f105aab33";
    let bytes = crate::preview_fixture::texts();
    assert_eq!(
        source_id(project, &bytes[0]),
        "3edc9d072dcffc20b7abff5602132bc7b1de56e658fa287c30b1e0152010e393"
    );
    assert_eq!(
        source_id(project, &bytes[2]),
        "be4b1b775711b3a0449e3611e35b447e457e8a1062100aa619ff43976d3261b5"
    );
}

// Recover both paths from the known fixture, including the unchanged XML
// that the paginated CLI intentionally omits. Neither the reported inventory
// nor the changed row is used to produce this expected plan.
fn expected(pair: &Value, local: &Value, texts: &[String; 3]) -> Option<Value> {
    let mut report = pair.clone();
    report.as_object_mut()?.remove("evidence_id");
    report["schema"] = json!(3);
    report["scope"] = json!("retained-git-plan-v3");
    report["tracked_files_verified"] = json!(true);
    report["current"] = local.clone();
    let mut digest = Sha256::new()
        .chain_update(b"retained-git-plan-v3\0")
        .chain_update(report.to_string().as_bytes());
    let xml = declaration();
    for (name, variants) in [(DECLARATION, [&xml; 3]), (MODULE, texts.each_ref())] {
        digest.update((name.len() as u64).to_be_bytes());
        digest.update(name);
        for bytes in variants {
            digest.update([1, 0]); // present, regular non-executable
            digest.update((bytes.len() as u64).to_be_bytes());
            digest.update(Sha256::digest(bytes.as_bytes()));
        }
    }
    let inventory = format!("{:x}", digest.finalize());
    let [base, current, upstream] = texts
        .each_ref()
        .map(|s| json!({"sha256":hash(s.as_bytes()),"size_bytes":s.len(),"mode":"100644"}));
    let rows = [
        json!({"path":MODULE,"action":"conflict","base":base,"current":current,"upstream":upstream}),
    ];
    let pages = [files::page_hash(&rows)];
    let counts =
        json!({"unchanged":1,"same_change":0,"keep_current":0,"take_upstream":0,"conflict":1});
    let id = files::identifier(&report, &inventory, &counts, &pages);
    report["plan"] = json!({"plan_id":id,"inventory_id":inventory,"page_hashes":pages,
        "total_paths":2,"changed_paths":1,"status":"conflict","counts":counts,"items":rows,
        "offset":0,"next_cursor":null});
    report["evidence_id"] = json!(hash(report.to_string().as_bytes()));
    Some(report)
}

fn selection(pair: &Value, side: &Value, snapshot: &Value, report: &Value) -> Option<Value> {
    let request = json!({"selection":{"project_id":pair["project_id"],"head":pair["head"],
        "base_snapshot":pair["base"]["snapshot"]["snapshot_id"],
        "snapshot":pair["upstream"]["snapshot"]["snapshot_id"],
        "git_sha256":pair["git_sha256"], "base_commit":pair["base"]["commit"],
        "tip_commit":pair["upstream"]["commit"]},"current_snapshot":snapshot["snapshot_id"],
        "current_commit":side["current"]["commit"]});
    files::correlate(
        request.to_string().as_bytes(),
        report.to_string().as_bytes(),
    )
    .ok()
}

pub(super) fn verified(git: &Value, texts: &[String; 3]) -> bool {
    let (pair, merge, files) = (&git["observation"], &git["merge"], &git["files"]);
    let (side, report, timing) = (
        &merge["observation"],
        &files["observation"],
        &files["timing"],
    );
    let current = &report["current"];
    let snapshot = &files["current_snapshot"];
    let Some(project) = pair["project_id"].as_str() else {
        return false;
    };
    files["cache_unchanged"] == true
        && ["base", "current", "upstream"]
            .into_iter()
            .zip(texts)
            .all(|(name, text)| report[name]["source_digest"] == source_id(project, text))
        && files["refusals"]
            == json!([
                "GIT_TREE_MISMATCH",
                "PROJECT_FORBIDDEN",
                "GIT_PLAN_CURSOR_INVALID"
            ])
        && snapshot == &current["snapshot"]
        && current["git_metadata_files"] == 0
        && ["base", "upstream"]
            .iter()
            .all(|k| snapshot != &pair[k]["snapshot"] && current["tree"] != pair[k]["tree"])
        && ["commit", "tree", "object_format", "files"]
            .iter()
            .all(|k| current[k] == side["current"][k])
        && timing["scope"] == "saved-draft-and-third-snapshot-v1"
        && samples_valid(timing, Some((1, 1)))
        && ["elapsed_us", "peak_rss_bytes"]
            .iter()
            .all(|k| merge[k] == timing["medians"]["before"][k])
        && timing["samples"].as_array().is_some_and(|rows| {
            rows.iter().all(|row| {
                let selected = if row["path"] == "before" {
                    side
                } else {
                    report
                };
                row["evidence_id"] == selected["evidence_id"]
            })
        })
        && expected(pair, current, texts).as_ref() == Some(report)
        && selection(pair, side, snapshot, report).as_ref() == Some(&files["correlation"])
}

#[cfg(test)]
pub(super) fn synthetic(git: &mut Value, texts: &[String; 3]) {
    let (pair, side) = (&git["observation"], &git["merge"]["observation"]);
    let id = "4".repeat(64);
    let snapshot = json!({"project_id":pair["project_id"],"snapshot_id":id,"manifest_hash":id});
    let mut local = pair["base"].clone();
    local["snapshot"] = snapshot.clone();
    for k in ["commit", "tree"] {
        local[k] = side["current"][k].clone();
    }
    local["source_digest"] = json!(source_id(pair["project_id"].as_str().unwrap(), &texts[1]));
    let report = expected(pair, &local, texts).unwrap();
    let link = selection(pair, side, &snapshot, &report).unwrap();
    let mut samples = Vec::new();
    for trial in 0..6 {
        for slot in [trial % 2, 1 - trial % 2] {
            let (path, row) = if slot == 0 {
                ("before", side)
            } else {
                ("after", &report)
            };
            samples.push(
                json!({"path":path,"trial":trial,"processes":1,"evidence_id":row["evidence_id"],
                "elapsed_us":11+slot,"peak_rss_bytes":21+slot}),
            );
        }
    }
    git["files"] = json!({"current_snapshot":snapshot,"observation":report,"correlation":link,
        "cache_unchanged":true,"refusals":["GIT_TREE_MISMATCH","PROJECT_FORBIDDEN","GIT_PLAN_CURSOR_INVALID"],
        "timing":{"scope":"saved-draft-and-third-snapshot-v1","samples":samples,"medians":{
            "before":{"elapsed_us":11,"peak_rss_bytes":21},"after":{"elapsed_us":12,"peak_rss_bytes":22}}}});
}
