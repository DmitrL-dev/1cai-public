//! Synthetic debugger events over a real retained draft read by the installed
//! CLI or SDK. Only IDs, normalized locations and verdicts leave the fixture.
//! Nothing here launches a debugger or attests to a database or an executable.
use base64::{engine::general_purpose::STANDARD, Engine};
use rentgen_workbench_runtime::revision::compare_breakpoints;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn id(v: &Value) -> Value {
    json!(format!("{:x}", Sha256::digest(v.to_string().as_bytes())))
}

pub(crate) fn replay(page: &Value, selected: &Value, text: &[u8], saved: &Value) -> Option<Value> {
    let mut payload = STANDARD.decode(page["source"]["data"].as_str()?).ok()?;
    payload.extend_from_slice(text);
    let template: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/breakpoint-session.json")).ok()?;
    let mut trace = template["trace"].clone();
    let target = &trace["execution"]["target"];
    let mut header =
        json!({"selection":selected,"verification":page["verification"],"target":target});
    let db = &trace["execution"]["database_id"];
    header["selection"]["expected_database_id"] = db.clone();
    let reference = &selected["source_ref"];
    let object = &selected["identity"]["object"]["uuid"];
    let sha = &saved["saved_sha256"];
    let module = &saved["module_input_id"];
    let inputs = &saved["build_inputs_id"];
    let artifact_sha = id(&json!({"synthetic_debug_artifact":inputs}));
    let mut build = json!({"schema":3,"operation_id":template["observations"]["artifact"]["operation_id"],
        "project_id":reference["snapshot"]["project_id"],"snapshot_id":reference["snapshot"]["snapshot_id"],
        "layer":reference["layer_id"],"relative_path":reference["relative_path"],"object_uuid":object,
        "module_input_id":module,"build_inputs_id":inputs,"source_sha256":sha,
        "artifact_sha256":artifact_sha,"backend":"designer","check":{"status":"passed","sha256":sha}});
    let artifact = id(&build);
    build["artifact_id"] = artifact.clone();
    build["transition"] = json!("build");
    build["transition_id"] = id(&build);
    let mut applied = json!({"schema":1,"operation_id":template["observations"]["applied"]["operation_id"],
        "database_id":db,"artifact_id":artifact,"artifact_sha256":artifact_sha,
        "source_sha256":sha,"running_revision":sha,"transition":"apply",
        "readback":{"confirmed":true,"artifact_id":artifact}});
    applied["transition_id"] = id(&applied);
    let observations = json!({"schema":3,"source_format":selected["identity"]["source_format"],
        "source":{"project_id":build["project_id"],"snapshot_id":build["snapshot_id"],
            "layer":build["layer"],"relative_path":build["relative_path"],"object_uuid":object,
            "saved_sha256":sha,"buffer_sha256":null},"artifact":build,"applied":applied});
    let exec = &mut trace["execution"];
    exec["apply_transition_id"] = applied["transition_id"].clone();
    exec["artifact_id"] = artifact;
    exec["module_input_id"] = module.clone();
    exec["build_inputs_id"] = inputs.clone();
    exec["source_sha256"] = sha.clone();
    let link = id(&json!({"schema":1,"kind":"rentgen.debug-execution","execution":exec}));
    for entry in trace["events"].as_array_mut()? {
        entry["execution_id"] = link.clone();
        if let Some(mapped) = entry["event"].get_mut("mapped") {
            mapped["module_input_id"] = module.clone();
            mapped["source_sha256"] = sha.clone();
        }
    }
    let receipts = serde_json::to_vec(&observations).ok()?;
    let compare = |h: &Value, t: &Value| {
        compare_breakpoints(
            h.to_string().as_bytes(),
            &receipts,
            t.to_string().as_bytes(),
            &payload,
        )
        .ok()
    };
    let report = compare(&header, &trace)?;
    if !report["mismatch"].is_null()
        || report["execution_id"] != link
        || report["artifact_id"] != applied["artifact_id"]
        || report["reasons"] != json!([])
    {
        return None;
    }
    let mut changes = json!({});
    for key in [
        "session_id",
        "process_instance_id",
        "connection_id",
        "revision",
    ] {
        let mut changed = header.clone();
        if key == "revision" {
            let n = changed["selection"]["draft"]["revision"]
                .as_u64()?
                .checked_add(1)?;
            changed["selection"]["draft"]["revision"] = json!(n);
        } else {
            changed["target"][key] = json!("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee");
        }
        let result = compare(&changed, &trace)?;
        let points = result["points"].as_array()?;
        if points.len() != 3
            || points.iter().any(|p| {
                p["state"] != "stale"
                    || p.get("resolved").is_some()
                    || p["reason"] != result["mismatch"]
            })
        {
            return None;
        }
        changes[key] = result["mismatch"].clone();
    }
    let mut delayed = trace.clone();
    delayed["events"][3]["execution_id"] = json!("c".repeat(64));
    let late = compare(&header, &delayed)?;
    Some(
        json!({"schema":1,"scope":"retained-draft-synthetic-breakpoints-v1","native_executed":false,
        "write_allowed":report["write_allowed"],"live_verified":report["live_verified"],
        "module_input_id":report["module_input_id"],"build_inputs_id":report["build_inputs_id"],
        "saved_sha256":report["saved_sha256"],"points":report["points"],"changes":changes,
        "delayed":late["points"][0]}),
    )
}
