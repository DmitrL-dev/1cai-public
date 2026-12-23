use rentgen_workbench_runtime::operation::process;
use serde_json::{json, Value};
const RUN: &str = "00112233-4455-4677-8899-000000000001";
const PROJECT: &str = "00112233-4455-4677-8899-000000000002";
const DRAFT: &str = "00112233-4455-4677-8899-000000000003";

fn sample(kind: &str) -> (Value, Value, Value) {
    let proposal = "a".repeat(64);
    let source = json!({"snapshot":{"project_id":PROJECT},"raw_sha256":"b".repeat(64)});
    let mut intent = json!({"id":RUN,"receipt":{"project_id":PROJECT,"draft_id":DRAFT,"revision":1,
    "source_ref":source,"proposal_content_id":proposal},"created_at":"2026-12-22T00:00:00Z"});
    let mut input = json!({"source_ref":source,"proposal_content_id":proposal});
    match kind {
        "platform" => {
            intent["platform"] = json!(r"C:\test\1cv8.exe");
            intent["platformHash"] = json!("d".repeat(64));
            input["platform_executable"] = intent["platform"].clone();
            input["platform_executable_sha256"] = intent["platformHash"].clone();
            input["profile"] = json!("native-compile-v1");
        }
        "tests" => {
            intent["profile"] = json!({"profile_id":"c".repeat(64)});
            input["profile_id"] = intent["profile"]["profile_id"].clone();
        }
        "bsl" => {}
        _ => unreachable!(),
    }
    (
        intent,
        json!({"op":"read","id":RUN,"kind":kind,"status":"incomplete"}),
        json!({"run_id":RUN,"project_id":PROJECT,"input":input}),
    )
}
fn run(cmd: &Value, intent: &Value) -> Result<Value, &'static str> {
    process(cmd.to_string().as_bytes(), intent.to_string().as_bytes())
}
fn stop(kind: &str, intent: &Value, dispatched: bool, canceled: bool) -> Value {
    run(&json!({"op":"stop","id":RUN,"kind":kind,"dispatched":dispatched,"cancel_requested":canceled}),intent).unwrap()["marker"].clone()
}

#[test]
fn pinned_compile_intent_must_not_recover_as_a_content_only_run() {
    let (mut intent, mut cmd, request) = sample("platform");
    intent["bind_save"] = true.into();
    intent["receipt"]["operation_id"] = "00112233-4455-4677-8899-000000000004".into();
    intent["receipt"]["action"] = "draft.saved".into();
    intent["receipt"]["status"] = "active".into();
    intent["receipt"]["outcome"] = "committed".into();
    let source = &mut intent["receipt"]["source_ref"];
    source["snapshot"]["snapshot_id"] = "c".repeat(64).into();
    source["snapshot"]["manifest_hash"] = "c".repeat(64).into();
    source["layer_id"] = "base".into();
    source["relative_path"] = "CommonModules/Probe/Ext/Module.bsl".into();
    cmd["request"] = request;
    cmd["request"]["input"]["source_ref"] = intent["receipt"]["source_ref"].clone();
    cmd["status"] = "completed".into();
    assert!(run(&cmd, &intent).is_err());
    cmd["status"] = "incomplete".into();
    assert!(run(&cmd, &intent).is_err());
    cmd.as_object_mut().unwrap().remove("request");
    assert_eq!(
        run(&cmd, &intent).unwrap()["recovery"]["state"],
        "outcome_unknown"
    );
}

#[test]
fn unknown_and_canceled_stay_distinct_on_restart() {
    for kind in ["tests", "platform", "bsl"] {
        let (intent, mut query, request) = sample(kind);
        let initial = &run(&query, &intent).unwrap()["recovery"];
        assert_eq!(initial["state"], "outcome_unknown");
        assert_eq!(initial["dispatch_attempted"], Value::Null);
        assert_eq!(initial["cancel_requested"], Value::Null);
        for (sent, cancel) in [(false, true), (true, true), (true, false)] {
            let marker = stop(kind, &intent, sent, cancel);
            assert!(!marker.to_string().contains(PROJECT));
            query["marker"] = marker;
            let result = &run(&query, &intent).unwrap()["recovery"];
            assert_eq!(
                result["state"],
                if sent { "outcome_unknown" } else { "canceled" }
            );
            assert_eq!(result["cancel_requested"], cancel);
            assert_eq!(result["dispatch_attempted"], sent);
            assert_eq!(result["automatic_retry"], false);
        }
        query["marker"] = stop(kind, &intent, false, true);
        query["request"] = request;
        assert_eq!(run(&query, &intent), Err("RUN_RECOVERY_MISMATCH"));
        query["request"] = Value::Null;
        query["status"] = json!("completed");
        assert_eq!(run(&query, &intent), Err("RUN_RECOVERY_MISMATCH"));
    }
}

#[test]
fn a_verified_result_can_arrive_after_lost_reply_or_cancel() {
    for kind in ["tests", "platform", "bsl"] {
        let (intent, mut q, request) = sample(kind);
        q["marker"] = stop(kind, &intent, true, true);
        q["status"] = json!("completed");
        if kind != "bsl" {
            assert!(run(&q, &intent).is_err());
            q["request"] = request;
        }
        assert_eq!(run(&q, &intent).unwrap()["recovery"]["state"], "completed");
        q["status"] = json!("failed");
        if kind == "bsl" {
            assert!(run(&q, &intent).is_err());
        } else {
            assert_eq!(run(&q, &intent).unwrap()["recovery"]["state"], "failed");
        }
    }
}

#[test]
fn execution_inputs_and_stop_markers_are_bound_to_the_original_intent() {
    for kind in ["tests", "platform"] {
        let (intent, mut q, request) = sample(kind);
        q["request"] = request;
        q["marker"] = stop(kind, &intent, true, false);
        assert_eq!(
            run(&q, &intent).unwrap()["recovery"]["state"],
            "outcome_unknown"
        );
        let mut keys = vec!["proposal_content_id", "source_ref"];
        if kind == "tests" {
            keys.push("profile_id");
        } else {
            keys.extend([
                "platform_executable",
                "platform_executable_sha256",
                "profile",
            ]);
        }
        for field in keys {
            let mut changed = q.clone();
            changed["request"]["input"][field] = json!("other");
            assert_eq!(run(&changed, &intent), Err("RUN_RECOVERY_MISMATCH"));
        }
        let mut other = intent.clone();
        other["receipt"]["revision"] = json!(2);
        assert!(run(&q, &other).is_err());
        let raw = q["marker"].as_str().unwrap().to_owned();
        for text in [
            raw.replace("false", "true"),
            raw.replace(RUN, DRAFT),
            format!("{raw} "),
            String::new(),
            "x".repeat(1025),
        ] {
            q["marker"] = json!(text);
            assert!(run(&q, &intent).is_err());
        }
        q["marker"] = Value::Null;
        q["automatic_retry"] = json!(true);
        assert!(run(&q, &intent).is_err());
    }
    assert!(process(&[b' '; 32769], b"{}").is_err());
    assert!(process(b"{}", &[b' '; 65537]).is_err());
}
