use rentgen_workbench_runtime::{
    bsl_update,
    git_binding::{correlate, correlate_plan},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn seal(observation: &mut Value) {
    observation.as_object_mut().unwrap().remove("evidence_id");
    observation["evidence_id"] = json!(format!("{:x}", Sha256::digest(observation.to_string())));
}

fn example(width: usize) -> (Value, Value) {
    let project = "41fbc078-780c-46e5-b644-07543fad5968";
    let pin = |c: &str| json!({"project_id":project,"snapshot_id":c.repeat(64),"manifest_hash":c.repeat(64)});
    let head = json!({"project_id":project,"snapshot":pin("b"),"revision":3,"source_revision":1});
    let tree = |c: &str, i: &str| {
        json!({"snapshot":pin(c),"commit":i.repeat(width),"tree":"c".repeat(width),
        "object_format":if width==40{"sha1"}else{"sha256"},"source_digest":"7".repeat(64),
        "files":17,"git_metadata_files":0,"tree_entries_outside_snapshot":1,"tree_entries_outside_layers":2})
    };
    let request = json!({"project_id":project,"head":head,"base_snapshot":"a".repeat(64),
        "snapshot":"b".repeat(64),"git_sha256":"9".repeat(64),"base_commit":"1".repeat(width),
        "tip_commit":"2".repeat(width),"plan_id":"e".repeat(64)});
    let mut observation = json!({"scope":"retained-git-base-v1","schema":1,"project_id":project,"head":head,
        "base":tree("a","1"),"upstream":tree("b","2"),"merge_base":"1".repeat(width),
        "git_sha256":"9".repeat(64),"git_ancestry_verified":true,"vendor_verified":false,
        "capture_origin_verified":false,"write_allowed":false,"live_verified":false,"full_tree_verified":false});
    seal(&mut observation);
    (request, observation)
}

fn verify(request: &Value, observation: &Value) -> Result<Value, &'static str> {
    correlate(
        request.to_string().as_bytes(),
        observation.to_string().as_bytes(),
    )
}

fn comparison(request: &Value, report: &Value) -> Value {
    let texts = [
        "Procedure Test()\nX = 1;\nEndProcedure\n",
        "Procedure Test()\nX = 2;\nEndProcedure\n",
        "Procedure Test()\nX = 3;\nEndProcedure\n",
    ];
    let sha = |s: &str| format!("{:x}", Sha256::digest(s.as_bytes()));
    let project = &request["project_id"];
    let path = "CommonModules/Orders/Ext/Module.bsl";
    let row = |name: &str, text: &str| {
        let snapshot = &report[name]["snapshot"];
        let binding = json!({"project_id":project,"snapshot":snapshot["snapshot_id"],"sha256":sha(text),
            "path":format!("base/{path}"),"source_format":"designer_xml","encoding":"xml","owner":null,
            "object":{"name":"Orders","path":"base/CommonModules/Orders.xml","kind":"CommonModule",
                "uuid":"6c3aa139-ff21-41d5-9da5-14479999d588","sha256":sha("descriptor")}});
        let reference = json!({"relative_path":path,"layer_id":"base","raw_sha256":sha(text),"snapshot":snapshot});
        (binding, reference)
    };
    let (base, first) = row("base", texts[0]);
    let (upstream, next) = row("upstream", texts[2]);
    let header = json!({"base":base,"upstream":upstream,"source_ref":first,"upstream_ref":next,
        "head":request["head"],"proposal_content_id":sha("proposal"),"sizes":texts.map(str::len),
        "draft":{"draft_id":"ad9e0db2-be68-4ad1-8550-491db562ea0d","revision":4,
            "operation_id":"41a0045b-ac8f-4975-a68f-a29bff86629b","sha256":sha(texts[1])}});
    bsl_update::preview(header.to_string().as_bytes(), texts.concat().as_bytes()).unwrap()["plan"]
        .clone()
}

fn verify_plan(request: &Value, report: &Value, plan: &Value) -> Result<Value, &'static str> {
    correlate_plan(
        request.to_string().as_bytes(),
        report.to_string().as_bytes(),
        plan.to_string().as_bytes(),
    )
}

#[test]
fn an_arbitrary_plan_hash_is_insufficient_to_claim_a_bsl_binding() {
    let (request, report) = example(40);
    assert_eq!(verify(&request, &report), Err("GIT_BASE_MISMATCH"));
}

#[test]
fn correlation_links_only_the_exact_plan_to_the_observation_without_promoting_its_scope() {
    for width in [40, 64] {
        let (mut req, mut report) = example(width);
        let plan = comparison(&req, &report);
        req["plan_id"] = plan["plan_id"].clone();
        let link = verify_plan(&req, &report, &plan).unwrap();
        assert_eq!(link["plan_id"], req["plan_id"]);
        assert_eq!(link["evidence_id"], report["evidence_id"]);
        assert_eq!(link["live_verified"], false);
        assert_eq!(link["write_allowed"], false);
        assert!(link.get("git_ancestry_verified").is_none());
        assert_eq!(link, verify_plan(&req, &report, &plan).unwrap());
        req["plan_id"] = json!("f".repeat(64));
        assert!(verify_plan(&req, &report, &plan).is_err());
        req["plan_id"] = plan["plan_id"].clone();
        report["base"]["git_metadata_files"] = json!(1);
        seal(&mut report);
        let updated = verify_plan(&req, &report, &plan).unwrap();
        assert_ne!(updated["comparison_id"], link["comparison_id"]);
        assert_eq!(updated["plan_id"], link["plan_id"]);
        report["base"]["files"] = json!(1);
        seal(&mut report);
        assert!(verify_plan(&req, &report, &plan).is_err());
        req["plan_id"] = Value::Null;
        assert!(verify_plan(&req, &report, &plan).is_err());
        assert!(verify(&req, &report).unwrap()["plan_id"].is_null());
    }
}

#[test]
fn rehashed_plan_still_has_to_match_both_snapshots_the_head_and_the_owner() {
    let (mut req, report) = example(40);
    let plan = comparison(&req, &report);
    for (pointer, value) in [
        ("/live_verified", json!(true)),
        ("/write_allowed", json!(true)),
        ("/ancestry_verified", json!(true)),
        ("/inputs/head/revision", json!(5)),
        ("/inputs/base/object/uuid", json!("not-the-owner")),
        ("/inputs/base/snapshot", json!("a".repeat(63))),
        ("/inputs/draft/revision", json!(0)),
        (
            "/inputs/upstream_ref/relative_path",
            json!(".git/objects/missing"),
        ),
    ] {
        let mut bad = plan.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        bad.as_object_mut().unwrap().remove("plan_id");
        bad["plan_id"] = json!(format!("{:x}", Sha256::digest(bad.to_string())));
        req["plan_id"] = bad["plan_id"].clone();
        assert!(verify_plan(&req, &report, &bad).is_err(), "{pointer}");
    }
    let mut other = report.clone();
    let pin = json!("c".repeat(64));
    other["base"]["snapshot"]["snapshot_id"] = pin.clone();
    other["base"]["snapshot"]["manifest_hash"] = pin;
    let alien = comparison(&req, &other);
    req["plan_id"] = alien["plan_id"].clone();
    assert_eq!(verify_plan(&req, &report, &alien), Err("GIT_BASE_MISMATCH"));
}

#[test]
fn stale_heads_and_unsupported_claims_cannot_be_repaired_by_rehashing() {
    let (mut req, original) = example(40);
    req["plan_id"] = Value::Null;
    assert!(verify(&req, &original).is_ok());
    for (pointer, value) in [
        ("/base/files", json!(0)),
        ("/git_sha256", json!("8".repeat(64))),
        ("/merge_base", json!("2".repeat(40))),
        ("/project_id", json!("11111111-1111-4111-8111-111111111111")),
        ("/base/snapshot/project_id", json!("another-project")),
        ("/head/revision", json!(4)),
        ("/head/source_revision", json!(4)),
        ("/git_ancestry_verified", json!(false)),
        ("/base/object_format", json!("sha256")),
        ("/base/snapshot/snapshot_id", json!("b".repeat(64))),
        ("/upstream/commit", json!("1".repeat(40))),
        ("/upstream/tree", json!("1".repeat(64))),
        ("/vendor_verified", json!(true)),
        ("/capture_origin_verified", json!(true)),
        ("/write_allowed", json!(true)),
        ("/full_tree_verified", json!(true)),
        ("/live_verified", json!(true)),
    ] {
        let mut report = original.clone();
        *report.pointer_mut(pointer).unwrap() = value;
        seal(&mut report);
        assert_eq!(verify(&req, &report), Err("GIT_BASE_MISMATCH"), "{pointer}");
    }
    let mut report = original.clone();
    report["upstream"]["tree"] = json!("d".repeat(40));
    assert!(verify(&req, &report).is_err());
    report["user_input"] = json!(true);
    seal(&mut report);
    assert!(verify(&req, &report).is_err());
    assert!(correlate(&[0; 8193], b"").is_err());
    assert!(correlate(b"", &[0; 16385]).is_err());
}
