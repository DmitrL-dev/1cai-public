use rentgen_workbench_runtime::revision::compare;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const FIXTURE: &[u8] = include_bytes!("fixtures/revision-observations.json");
const BOUND: &[u8] = include_bytes!("fixtures/revision-bound-draft.json");
fn sample() -> (Value, Value) {
    let obs: Value = serde_json::from_slice(FIXTURE).unwrap();
    let s = &obs["source"];
    let selection = json!({"source_ref":{"snapshot":{"project_id":s["project_id"],
        "snapshot_id":s["snapshot_id"],"manifest_hash":s["snapshot_id"]},
        "layer_id":s["layer"],"relative_path":s["relative_path"],"raw_sha256":s["saved_sha256"]},
        "expected_database_id":"Учебная"});
    (selection, obs)
}
fn check(input: &Value, doc: &Value) -> Value {
    compare(input.to_string().as_bytes(), doc.to_string().as_bytes()).unwrap()
}
fn rehash(row: &mut Value) {
    row.as_object_mut().unwrap().remove("transition_id");
    let id = format!("{:x}", Sha256::digest(row.to_string().as_bytes()));
    row["transition_id"] = json!(id);
}
#[test]
fn module_identity_rechecks_source_and_disagrees_with_a_consistent_foreign_receipt() {
    let (mut input, obs) = sample();
    let s = &obs["source"];
    let binding = json!({"project_id":s["project_id"],"snapshot":s["snapshot_id"],
        "path":"main/CommonModules/Пример/Ext/Module.bsl","sha256":s["saved_sha256"],
        "encoding":"xml","source_format":"designer_xml","owner":null,
        "object":{"kind":"CommonModule","name":"Пример","uuid":s["object_uuid"],
            "path":"main/CommonModules/Пример.xml","sha256":"f".repeat(64)}});
    input["identity"] = binding.clone();
    let result = check(&input, &obs);
    assert_eq!(result["identity"], binding);
    assert_eq!(result["receipts_match"], true);
    assert_eq!(result["live_verified"], false);
    let absent = compare(input.to_string().as_bytes(), b"").unwrap();
    assert_eq!(absent["identity"], binding);
    assert_eq!(absent["build"], "unobserved");
    for (key, value) in [
        ("project_id", json!("cccccccc-cccc-4ccc-8ccc-cccccccccccc")),
        ("snapshot", json!("c".repeat(64))),
        ("path", json!("addon/CommonModules/Пример/Ext/Module.bsl")),
        ("sha256", json!("d".repeat(64))),
    ] {
        let mut bad = input.clone();
        bad["identity"][key] = value;
        assert!(compare(bad.to_string().as_bytes(), b"").is_err());
    }
    for (key, value) in [
        ("path", json!("main/CommonModules/Другой.xml")),
        ("name", json!("Другой")),
        ("kind", json!("Form")),
        ("uuid", json!("00000000-0000-0000-0000-000000000000")),
    ] {
        let mut bad = input.clone();
        bad["identity"]["object"][key] = value;
        assert!(compare(bad.to_string().as_bytes(), b"").is_err());
    }
    input["identity"]["object"]["uuid"] = json!("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
    let other = check(&input, &obs);
    assert_eq!(other["reasons"], json!(["descriptor_identity_differs"]));
    assert_eq!(other["build"], "stale");
    assert_eq!(other["database"], "stale");
    assert_eq!(other["receipts_match"], false);
    assert!(other.get("artifact_id").is_none());
    input["identity"] = binding;
    input["identity"]["source_format"] = json!("edt");
    assert_eq!(check(&input, &obs)["receipts_match"], false);
}
#[test]
fn exact_python_receipts_refer_to_a_saved_revision_only() {
    let (input, mut obs) = sample();
    let result = check(&input, &obs);
    assert_eq!(result["receipts_match"], true);
    assert_eq!(result["live_verified"], false);
    assert_eq!(result["editor"], "read_only");
    assert_eq!(result["database"], "receipt_matched");
    assert_eq!(result["artifact_id"], obs["artifact"]["artifact_id"]);
    assert_eq!(result["reasons"], json!([]));
    obs["applied"] = Value::Null;
    let result = check(&input, &obs);
    assert_eq!(result["build"], "passed");
    assert_eq!(result["database"], "unobserved");
    assert_eq!(result["receipts_match"], false);
    obs["artifact"] = Value::Null;
    let source = check(&input, &obs);
    assert_eq!(source["build"], "unobserved");
    let absent = compare(input.to_string().as_bytes(), b"").unwrap();
    assert_eq!(absent["database"], "unobserved");
    assert!(absent.get("object_uuid").is_none());
}

#[test]
fn save_and_editor_never_advance_build_or_application() {
    let (mut input, obs) = sample();
    let original = input["source_ref"]["raw_sha256"].clone();
    input["working"] = json!({"disk_sha256":original,"dirty":true,"save_unresolved":false});
    let dirty = check(&input, &obs);
    assert_eq!(dirty["reasons"], json!(["editor_buffer_unsaved"]));
    assert_eq!(dirty["database"], "receipt_matched");
    assert_eq!(dirty["receipts_match"], false);
    input["working"] = json!({"disk_sha256":"e".repeat(64),"dirty":false,"save_unresolved":true});
    let lost = check(&input, &obs);
    assert_eq!(
        lost["reasons"],
        json!(["save_outcome_unknown", "working_copy_differs"])
    );
    assert_eq!(lost["saved_sha256"], original);
    input["working"]["save_unresolved"] = json!(false);
    input["draft"] = json!({"draft_id":"12345678-1234-4444-aaaa-aaaaaaaaaaaa","revision":3,
        "operation_id":"33333333-3333-4333-8333-333333333333", "sha256":"e".repeat(64)});
    let saved = check(&input, &obs);
    assert_eq!(saved["editor"], "clean");
    assert_eq!(saved["revision"], 3);
    assert_eq!(saved["build"], "stale");
    assert_eq!(saved["database"], "stale");
    assert_eq!(saved["reasons"], json!(["source_revision_differs"]));
    input["draft"]["operation_id"] = obs["artifact"]["operation_id"].clone();
    assert_eq!(
        compare(input.to_string().as_bytes(), FIXTURE),
        Err("WORKBENCH_BINDING_MISMATCH")
    );
}

#[test]
fn a_build_belongs_to_one_saved_module_and_one_exact_draft_receipt() {
    let data: Value = serde_json::from_slice(BOUND).unwrap();
    let (input, obs) = (&data["selection"], &data["observations"]);
    let matched = check(input, obs);
    assert_eq!(matched["receipts_match"], true);
    assert_eq!(matched["live_verified"], false);
    assert_eq!(matched["receipt_binding"], "matched");
    assert_eq!(
        matched["module_input_id"],
        obs["artifact"]["module_input_id"]
    );
    assert_eq!(matched["artifact_id"], obs["applied"]["artifact_id"]);
    let mut snapshot = input.clone();
    snapshot["draft"] = Value::Null;
    snapshot["proposal_content_id"] = Value::Null;
    let bare = check(&snapshot, obs);
    assert_eq!(bare["module_input_id"], input["snapshot_input_id"]);
    assert_eq!(bare["receipts_match"], false);
    assert_eq!(bare["reasons"], json!(["module_input_differs"]));
    for (field, value) in [
        ("revision", json!(2)),
        ("draft_id", json!("22222222-1234-4444-aaaa-aaaaaaaaaaaa")),
        (
            "operation_id",
            json!("66666666-6666-4666-8666-666666666666"),
        ),
    ] {
        let mut copy = input.clone();
        copy["draft"][field] = value;
        let changed = check(&copy, obs);
        assert_eq!(changed["receipts_match"], false);
        assert_eq!(changed["receipt_binding"], "different");
        assert_eq!(changed["build"], "stale");
        assert_eq!(changed["database"], "stale");
        assert_ne!(changed["module_input_id"], matched["module_input_id"]);
    }
    let mut copy = input.clone();
    copy["proposal_content_id"] = json!("8".repeat(64));
    assert_eq!(
        check(&copy, obs)["reasons"],
        json!(["module_input_differs"])
    );
    copy["proposal_content_id"] = Value::Null;
    assert_eq!(
        check(&copy, obs)["reasons"],
        json!(["module_input_unverified"])
    );
    let mut copy = input.clone();
    copy["working"] =
        json!({"dirty":true,"save_unresolved":false,"disk_sha256":input["draft"]["sha256"]});
    let dirty = check(&copy, obs);
    assert_eq!(dirty["module_input_id"], matched["module_input_id"]);
    assert_eq!(dirty["receipt_binding"], "matched");
    assert_eq!(dirty["receipts_match"], false);
    assert_eq!(dirty["reasons"], json!(["editor_buffer_unsaved"]));
}

#[test]
fn descriptor_and_outer_receipt_cannot_be_substituted_or_downgraded() {
    let data: Value = serde_json::from_slice(BOUND).unwrap();
    let (input, obs) = (&data["selection"], &data["observations"]);
    let mut other = input.clone();
    other["identity"]["object"]["sha256"] = json!("1".repeat(64));
    let run = |a: &Value, b: &Value| compare(a.to_string().as_bytes(), b.to_string().as_bytes());
    assert_eq!(run(&other, obs), Err("WORKBENCH_BINDING_MISMATCH"));
    other["snapshot_input_id"] = Value::Null;
    assert_eq!(check(&other, obs)["receipt_binding"], "different");
    other["identity"] = Value::Null;
    assert_eq!(check(&other, obs)["receipt_binding"], "unverified");
    let mut wrong = obs.clone();
    wrong["schema"] = json!(1);
    assert!(run(input, &wrong).is_err());
    let mut wrong = obs.clone();
    wrong["artifact"]["module_input_id"] = Value::Null;
    assert!(run(input, &wrong).is_err());
    wrong["artifact"]
        .as_object_mut()
        .unwrap()
        .remove("module_input_id");
    assert!(run(input, &wrong).is_err());
    let mut wrong = obs.clone();
    wrong["artifact"]["module_input_id"] = input["snapshot_input_id"].clone();
    rehash(&mut wrong["artifact"]);
    assert_eq!(run(input, &wrong), Err("WORKBENCH_BINDING_MISMATCH"));
    let (_, mut legacy) = sample();
    legacy["artifact"]["module_input_id"] = Value::Null;
    assert!(run(input, &legacy).is_err());
}

#[test]
fn a_legacy_snapshot_build_never_confirms_a_draft_with_the_same_text() {
    let (mut input, obs) = sample();
    for (revision, operation) in [
        (1, "33333333-3333-4333-8333-333333333333"),
        (3, "66666666-6666-4666-8666-666666666666"),
    ] {
        input["draft"] = json!({"draft_id":"12345678-1234-4444-aaaa-aaaaaaaaaaaa","revision":revision,
            "operation_id":operation,"sha256":input["source_ref"]["raw_sha256"]});
        let result = check(&input, &obs);
        assert_eq!(result["receipts_match"], false);
        assert_eq!(result["reasons"], json!(["draft_binding_missing"]));
        assert_eq!(result["build"], "stale");
        assert_eq!(result["database"], "stale");
        assert!(result.get("artifact_id").is_none());
    }
}

#[test]
fn equal_content_does_not_authorize_rebinding() {
    let (input, mut obs) = sample();
    for (key, other) in [
        ("project_id", "66666666-6666-4666-8666-666666666666"),
        ("object_uuid", "77777777-7777-4777-8777-777777777777"),
        ("snapshot_id", &"b".repeat(64)),
        ("relative_path", "CommonModules/Other/Module.bsl"),
        ("layer", "other"),
    ] {
        let mut changed = obs.clone();
        changed["source"][key] = json!(other);
        let result = check(&input, &changed);
        assert_eq!(result["build"], "stale", "{key}");
        assert_eq!(result["database"], "stale");
        assert_eq!(result["receipts_match"], false);
    }
    for (db, reason) in [
        (json!("Другая"), "database_identity_differs"),
        (Value::Null, "database_not_selected"),
    ] {
        let mut changed = input.clone();
        changed["expected_database_id"] = db;
        assert_eq!(check(&changed, &obs)["reasons"], json!([reason]));
    }
    for (field, reason) in [
        ("running_revision", "running_revision_unconfirmed"),
        ("artifact_sha256", "applied_artifact_differs"),
    ] {
        let mut changed = obs.clone();
        changed["applied"][field] = json!("7".repeat(64));
        rehash(&mut changed["applied"]);
        assert_eq!(check(&input, &changed)["reasons"], json!([reason]));
    }
    obs["applied"]["readback"]["confirmed"] = json!(false);
    rehash(&mut obs["applied"]);
    assert_eq!(
        check(&input, &obs)["reasons"],
        json!(["readback_unconfirmed"])
    );
}

#[test]
fn changed_digest_and_untyped_or_duplicate_values_cannot_pass() {
    let (input, obs) = sample();
    let raw = input.to_string();
    for field in ["artifact", "applied"] {
        for key in [
            "artifact_sha256",
            "source_sha256",
            "transition_id",
            "artifact_id",
        ] {
            let mut v = obs.clone();
            v[field][key] = json!("f".repeat(64));
            assert_eq!(
                compare(raw.as_bytes(), v.to_string().as_bytes()),
                Err("WORKBENCH_BINDING_MISMATCH")
            );
        }
    }
    let mut changed = obs.clone();
    changed["artifact"]["object_uuid"] = json!("77777777-7777-4777-8777-777777777777");
    rehash(&mut changed["artifact"]);
    assert_eq!(
        compare(raw.as_bytes(), changed.to_string().as_bytes()),
        Err("WORKBENCH_BINDING_MISMATCH")
    );
    let text = obs.to_string();
    for bad in [
        text.replacen("{", "{\"schema\":1,", 1),
        text.replace("\"schema\":1", "\"schema\":true"),
        text.replace("\"confirmed\":true", "\"confirmed\":1"),
        text.replace("\"schema\":1", "\"unexpected\":true,\"schema\":1"),
        " ".repeat(65537),
    ] {
        assert_eq!(
            compare(raw.as_bytes(), bad.as_bytes()),
            Err("WORKBENCH_STATE_INVALID")
        );
    }
    for bad in ["..", "NUL.xml", "Пример.", "COM².txt", "x//y", "a?b"] {
        let mut data = input.clone();
        data["source_ref"]["relative_path"] = json!(bad);
        assert_eq!(
            compare(data.to_string().as_bytes(), FIXTURE),
            Err("WORKBENCH_STATE_INVALID")
        );
    }
    assert!(compare(&[b' '; 32769], FIXTURE).is_err());
}
