use rentgen_workbench_runtime::revision::{compare, compare_inputs, verify_inputs};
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

fn id(value: &Value) -> Value {
    json!(format!(
        "{:x}",
        Sha256::digest(value.to_string().as_bytes())
    ))
}

fn inventory(row: &mut Value, other: &str) {
    let key = id(&json!({"schema":1,"kind":"rentgen.snapshot-module","identity":row["identity"]}));
    let mut set = json!({"schema":1,"scope":"retained-sources-v1","layers":2,
        "files":4,"other_bytes":290,"other_sha256":other,"snapshot_input_id":key});
    set["source_set_id"] = id(&set);
    row["source_set"] = set;
    row["snapshot_input_id"] = key;
}

fn retained(draft: bool, snapshot: &str) -> (Value, Value) {
    let mut selected = serde_json::from_slice::<Value>(BOUND).unwrap()["selection"].clone();
    inventory(&mut selected, &"a".repeat(64));
    let s = selected.as_object_mut().unwrap();
    if !draft {
        s.remove("draft");
        s.remove("proposal_content_id");
    }
    let mut latest = json!({"identity":s["identity"],"source_ref":s["source_ref"]});
    latest["identity"]["snapshot"] = json!(snapshot);
    let reference = &mut latest["source_ref"]["snapshot"];
    reference["snapshot_id"] = json!(snapshot);
    reference["manifest_hash"] = json!(snapshot);
    latest["head"] = json!({"snapshot":reference,"revision":7,"source_revision":6,
        "project_id":reference["project_id"]});
    inventory(&mut latest, &"a".repeat(64));
    (selected, latest)
}

fn inspect(selected: &Value, latest: &Value) -> Result<Value, &'static str> {
    compare_inputs(
        selected.to_string().as_bytes(),
        latest.to_string().as_bytes(),
    )
}

#[test]
fn checked_inputs_bind_original_and_saved_bytes_without_covering_a_dirty_editor() {
    let original = "\u{feff}Процедура Тест()\r\nКонецПроцедуры\r\n".as_bytes();
    let replacement = "// новая версия\n".as_bytes();
    let mut ids = Vec::new();
    for draft in [false, true] {
        let (mut selected, _) = retained(draft, &"a".repeat(64));
        let mut payload = original.to_vec();
        if draft {
            selected["draft"]["sha256"] = json!(format!("{:x}", Sha256::digest(replacement)));
            selected["working"] =
                json!({"dirty":true,"disk_sha256":"e".repeat(64),"save_unresolved":true});
            payload.extend_from_slice(replacement);
        }
        let proof = json!({"schema":1,"scope":"verified-retained-sources-v1","files":4,
            "module_bytes":original.len(),"bytes":290+original.len(),
            "source_set_id":selected["source_set"]["source_set_id"],"live_verified":false,"write_allowed":false});
        let header = json!({"selection":selected,"verification":proof});
        let verify = |meta: &Value, data: &[u8]| verify_inputs(meta.to_string().as_bytes(), data);
        let observed = verify(&header, &payload).unwrap();
        assert_eq!(observed["scope"], "retained-input-verification-v1");
        assert_eq!(observed["verification"], proof);
        assert_eq!(
            observed["saved_bytes"],
            290 + if draft {
                replacement.len()
            } else {
                original.len()
            }
        );
        assert_eq!(
            observed["editor"],
            if draft { "dirty" } else { "read_only" }
        );
        assert_eq!(observed["save_unresolved"], draft);
        assert_eq!(observed["live_verified"], false);
        assert_eq!(observed["write_allowed"], false);
        assert_eq!(
            observed["build_inputs_id"],
            compare(selected.to_string().as_bytes(), b"").unwrap()["build_inputs_id"]
        );
        assert!(!observed.to_string().contains("Тест()"));
        ids.push(observed["build_inputs_id"].clone());
        for n in [0, payload.len() - 1] {
            let mut data = payload.clone();
            data[n] ^= 1;
            assert!(verify(&header, &data).is_err());
        }
        for (field, value) in [
            ("schema", json!(2)),
            ("scope", json!("retained-sources-v1")),
            ("files", json!(3)),
            ("module_bytes", json!(original.len() + 1)),
            ("bytes", json!(0)),
            ("source_set_id", json!("f".repeat(64))),
            ("write_allowed", json!(true)),
            ("live_verified", json!(true)),
            ("unknown", json!(false)),
        ] {
            let mut bad = header.clone();
            bad["verification"][field] = value;
            assert!(verify(&bad, &payload).is_err(), "{field}");
        }
        let mut other = header.clone();
        inventory(&mut other["selection"], &"e".repeat(64));
        assert!(verify(&other, &payload).is_err());
        assert!(verify(&header, &payload[..payload.len() - 1]).is_err());
        payload.push(0);
        assert!(verify(&header, &payload).is_err());
        assert!(verify(&header, &vec![0; 2 * 1024 * 1024 + 1]).is_err());
    }
    assert_ne!(ids[0], ids[1]);
}

#[test]
fn saved_coverage_is_independent_of_the_editor_and_snapshot_identity() {
    for (snapshot, same) in [("a", true), ("b", false)] {
        let (mut selected, latest) = retained(false, &snapshot.repeat(64));
        let report = inspect(&selected, &latest).unwrap();
        assert_eq!(report["inputs_match"], true);
        assert_eq!(report["same_snapshot"], same);
        assert_eq!(report["head"], latest["head"]);
        assert_eq!(
            report["selected_inputs_id"] == report["head_inputs_id"],
            same
        );
        assert_eq!(report["live_verified"], false);
        assert_eq!(report["write_allowed"], false);
        selected["working"] =
            json!({"dirty":true,"disk_sha256":"e".repeat(64),"save_unresolved":true});
        let dirty = inspect(&selected, &latest).unwrap();
        assert_eq!(dirty["inputs_match"], true);
        assert_eq!(dirty["editor"], "dirty");
        assert_eq!(dirty["save_unresolved"], true);
        assert_eq!(dirty["selected_inputs_id"], report["selected_inputs_id"]);
    }
}

#[test]
fn reports_module_descriptor_and_peer_changes_separately() {
    let (mut selected, mut latest) = retained(true, &"b".repeat(64));
    selected["draft"]["sha256"] = json!("e".repeat(64));
    let digest = &selected["draft"]["sha256"];
    assert_ne!(digest, &latest["identity"]["sha256"]);
    let report = inspect(&selected, &latest).unwrap();
    assert_eq!(report["module_matches"], false);
    assert_eq!(report["inputs_match"], false);
    assert_eq!(report["other_files_match"], true);
    assert_eq!(report["descriptors_match"], true);
    latest["source_ref"]["raw_sha256"] = digest.clone();
    latest["identity"]["sha256"] = digest.clone();
    inventory(&mut latest, &"a".repeat(64));
    let report = inspect(&selected, &latest).unwrap();
    assert_eq!(report["inputs_match"], true);
    assert_ne!(report["selected_inputs_id"], report["head_inputs_id"]);
    inventory(&mut latest, &"b".repeat(64));
    let changed = inspect(&selected, &latest).unwrap();
    assert_eq!(changed["module_matches"], true);
    assert_eq!(changed["descriptors_match"], true);
    assert_eq!(changed["other_files_match"], false);
    assert_eq!(changed["inputs_match"], false);
    latest["identity"]["object"]["uuid"] = json!("44444444-4444-4444-8444-444444444444");
    inventory(&mut latest, &"c".repeat(64));
    let changed = inspect(&selected, &latest).unwrap();
    assert_eq!(changed["object_matches"], false);
    assert_eq!(changed["descriptors_match"], false);
    assert_eq!(changed["inputs_match"], false);
}

#[test]
fn refuses_inconsistent_heads_foreign_or_partial_sets_and_future_fields() {
    let (selected, latest) = retained(true, &"b".repeat(64));
    for (pointer, value) in [
        ("/source_set/other_bytes", json!(1)),
        ("/identity/sha256", json!("d".repeat(64))),
        ("/source_ref/layer_id", json!("elsewhere")),
        ("/source_ref/snapshot/snapshot_id", json!("a".repeat(64))),
        ("/head/snapshot/manifest_hash", json!("e".repeat(64))),
        (
            "/head/project_id",
            json!("cccccccc-cccc-4ccc-8ccc-cccccccccccc"),
        ),
        ("/head/revision", json!(0)),
        ("/head/source_revision", json!(9_007_199_254_740_992u64)),
        ("/snapshot_input_id", json!("e".repeat(64))),
        ("/source_set", Value::Null),
    ] {
        let mut bad = latest.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        assert!(inspect(&selected, &bad).is_err(), "{pointer}");
    }
    let (mut selected, mut same) = retained(true, &"a".repeat(64));
    inventory(&mut same, &"b".repeat(64));
    assert!(inspect(&selected, &same).is_err());
    let mut draft_head = latest.clone();
    draft_head["draft"] = selected["draft"].clone();
    assert!(inspect(&selected, &draft_head).is_err());
    selected["source_set"] = Value::Null;
    assert!(inspect(&selected, &latest).is_err());
}

#[test]
fn build_inputs_bind_the_rest_of_the_snapshot_and_the_exact_draft() {
    let data: Value = serde_json::from_slice(BOUND).unwrap();
    let mut input = data["selection"].clone();
    let mut doc = data["observations"].clone();
    let module = doc["artifact"]["module_input_id"].clone();
    let set = |other: &str| {
        let mut row = json!({"schema":1,"scope":"retained-sources-v1","layers":2,
            "files":4,"other_bytes":290,"other_sha256":other,
            "snapshot_input_id":data["selection"]["snapshot_input_id"]});
        row["source_set_id"] = id(&row);
        row
    };
    input["source_set"] = set(&"a".repeat(64));
    let candidate = id(&json!({"schema":1,"kind":"rentgen.build-inputs",
        "source_set_id":input["source_set"]["source_set_id"],"module_input_id":module}));
    let prior = check(&input, &doc);
    assert_eq!(prior["receipts_match"], true);
    assert_eq!(prior["build_inputs_binding"], "not_recorded");
    assert_eq!(prior["build_inputs_id"], candidate);
    doc["schema"] = json!(3);
    let build = &mut doc["artifact"];
    build["schema"] = json!(3);
    build["build_inputs_id"] = candidate;
    build.as_object_mut().unwrap().remove("transition_id");
    build.as_object_mut().unwrap().remove("artifact_id");
    let transition = build.as_object_mut().unwrap().remove("transition").unwrap();
    let artifact = id(build);
    build["transition"] = transition;
    build["artifact_id"] = artifact.clone();
    rehash(build);
    doc["applied"]["artifact_id"] = artifact.clone();
    doc["applied"]["readback"]["artifact_id"] = artifact;
    rehash(&mut doc["applied"]);
    let result = check(&input, &doc);
    assert_eq!(result["receipts_match"], true);
    assert_eq!(result["build_inputs_binding"], "matched");
    assert_eq!(result["live_verified"], false);
    let missing = check(&data["selection"], &doc);
    assert_eq!(missing["build_inputs_binding"], "unverified");
    assert_eq!(missing["build"], "stale");
    let mut changed = input.clone();
    changed["source_set"] = set(&"b".repeat(64));
    let mismatch = check(&changed, &doc);
    assert_eq!(mismatch["receipt_binding"], "matched");
    assert_eq!(mismatch["build_inputs_binding"], "different");
    assert_eq!(mismatch["database"], "stale");
    assert_eq!(mismatch["receipts_match"], false);
    let mut changed = input.clone();
    changed["draft"]["revision"] = json!(12345);
    assert_eq!(check(&changed, &doc)["build_inputs_binding"], "different");
    let run = |i: &Value, d: &Value| compare(i.to_string().as_bytes(), d.to_string().as_bytes());
    for (name, value) in [
        ("other_bytes", json!(291)),
        ("schema", json!(2)),
        ("files", json!(0)),
        ("snapshot_input_id", json!("a".repeat(64))),
        ("extra", json!(true)),
    ] {
        let mut bad = input.clone();
        bad["source_set"][name] = value;
        assert!(run(&bad, &doc).is_err());
    }
    let mut downgraded = doc.clone();
    downgraded["schema"] = json!(2);
    downgraded["artifact"]["schema"] = json!(2);
    assert!(run(&input, &downgraded).is_err());
    doc["artifact"]["build_inputs_id"] = Value::Null;
    assert!(run(&input, &doc).is_err());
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
