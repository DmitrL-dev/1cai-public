use rentgen_workbench_runtime::revision::compare_breakpoints;
use serde_json::{json, Value};

const INVALID: &str = "WORKBENCH_STATE_INVALID";
const MISMATCH: &str = "WORKBENCH_BINDING_MISMATCH";

fn sample() -> Value {
    serde_json::from_str(include_str!("fixtures/breakpoint-session.json")).unwrap()
}

fn frames(data: &Value) -> [String; 4] {
    let header = json!({"selection":data["selection"],"verification":data["verification"],
        "target":data["target"]});
    [
        header.to_string(),
        data["observations"].to_string(),
        data["trace"].to_string(),
        data["text"].as_str().unwrap().repeat(2),
    ]
}

fn run([h, o, t, b]: &[String; 4]) -> Result<Value, &'static str> {
    compare_breakpoints(h.as_bytes(), o.as_bytes(), t.as_bytes(), b.as_bytes())
}

fn check(data: &Value) -> Value {
    run(&frames(data)).unwrap()
}

#[test]
fn mapped_rejected_pending_are_distinct_and_historical() {
    let result = check(&sample());
    assert_eq!(result["scope"], "breakpoint-replay-v1");
    assert_eq!(result["live_verified"], false);
    assert_eq!(result["write_allowed"], false);
    assert_eq!(result["mismatch"], Value::Null);
    assert_eq!(result["reasons"], json!([]));
    assert_eq!(
        result["points"],
        json!([
            {"request":1,"requested":{"line":1,"column":1},"state":"bound","resolved":{"line":2,"column":1}},
            {"request":2,"requested":{"line":1,"column":11},"state":"rejected","reason":"no_executable_code"},
            {"request":3,"requested":{"line":2,"column":1},"state":"pending"}
        ])
    );
}

fn push(v: &mut Value, event: Value) {
    let trace = &mut v["trace"];
    let id = trace["events"][0]["execution_id"].clone();
    let events = trace["events"].as_array_mut().unwrap();
    events.push(json!({"sequence":events.len()+1,"execution_id":id,"event":event}));
    trace["event_count"] = json!(events.len());
}

fn stale(v: &Value, reason: &str) {
    let report = check(v);
    assert_eq!(report["mismatch"], reason);
    for row in report["points"].as_array().unwrap() {
        assert_eq!(row["state"], "stale");
        assert_eq!(row["reason"], reason);
        assert!(row.get("resolved").is_none());
    }
}

#[test]
fn switching_process_connection_or_session_loses_every_mapping() {
    for (key, reason) in [
        ("session_id", "session_changed"),
        ("process_instance_id", "process_changed"),
        ("connection_id", "connection_changed"),
    ] {
        let mut v = sample();
        v["target"][key] = json!("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee");
        stale(&v, reason);
        v["target"][key] = v["target"]["connection_id"].clone();
        if key != "connection_id" {
            assert_eq!(run(&frames(&v)), Err(INVALID))
        }
    }
    let mut v = sample();
    v["selection"]["expected_database_id"] = json!("Копия");
    stale(&v, "database_changed");
    v["selection"]
        .as_object_mut()
        .unwrap()
        .remove("expected_database_id");
    stale(&v, "database_changed");
}

#[test]
fn execution_pins_the_apply_and_the_complete_saved_set_even_for_identical_bytes() {
    use sha2::{Digest, Sha256};
    let mut v = sample();
    v["selection"]["draft"]["revision"] = json!(2);
    stale(&v, "revision_changed");
    let mut v = sample();
    v["selection"]["draft"]["operation_id"] = json!("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee");
    stale(&v, "revision_changed");
    for key in [
        "apply_transition_id",
        "artifact_id",
        "build_inputs_id",
        "module_input_id",
        "source_sha256",
    ] {
        let mut v = sample();
        let trace = &mut v["trace"];
        trace["execution"][key] = json!("0".repeat(64));
        let bound =
            json!({"schema":1,"kind":"rentgen.debug-execution","execution":trace["execution"]});
        let id = format!("{:x}", Sha256::digest(bound.to_string().as_bytes()));
        for item in trace["events"].as_array_mut().unwrap() {
            item["execution_id"] = json!(id);
        }
        stale(
            &v,
            if matches!(key, "artifact_id" | "apply_transition_id") {
                "deployment_changed"
            } else {
                "revision_changed"
            },
        );
    }
    let mut v = sample();
    let old: Value =
        serde_json::from_str(include_str!("fixtures/revision-bound-draft.json")).unwrap();
    v["observations"] = old["observations"].clone();
    stale(&v, "receipts_unconfirmed");
}

#[test]
fn unsaved_unconfirmed_or_changed_working_copy_blocks_binding() {
    for k in ["dirty", "save_unresolved", "disk_sha256"] {
        let mut v = sample();
        v["selection"]["working"] = json!({"dirty":false,"save_unresolved":false,"disk_sha256":v["selection"]["draft"]["sha256"]});
        assert_eq!(check(&v)["points"][0]["state"], "bound");
        v["selection"]["working"][k] = if k == "disk_sha256" {
            json!("b".repeat(64))
        } else {
            json!(true)
        };
        stale(&v, "receipts_unconfirmed");
    }
}

#[test]
fn stale_rejected_and_foreign_requests_never_revive() {
    for (field, reason) in [
        ("module_input_id", "source_mapping_changed"),
        ("source_sha256", "source_mapping_changed"),
        ("execution_id", "execution_changed"),
    ] {
        let mut v = sample();
        let delayed = v["trace"]["events"][3]["event"].clone();
        let response = &mut v["trace"]["events"][3];
        if field == "execution_id" {
            response[field] = json!("c".repeat(64));
        } else {
            response["event"]["mapped"][field] = json!("c".repeat(64));
        }
        push(&mut v, delayed);
        let points = &check(&v)["points"];
        assert_eq!(points[0]["state"], "stale");
        assert_eq!(points[0]["reason"], reason);
        assert!(points[0].get("resolved").is_none());
        assert_eq!(points[2]["state"], "pending");
    }
    let mut v = sample();
    let mut later = v["trace"]["events"][3]["event"].clone();
    push(&mut v, json!({"pending":{"request":1}}));
    assert_eq!(check(&v)["points"][0]["state"], "pending");
    assert!(check(&v)["points"][0].get("resolved").is_none());
    push(&mut v, later.clone());
    assert_eq!(check(&v)["points"][0]["state"], "bound");
    push(&mut v, json!({"invalidated":{"request":1}}));
    push(&mut v, later.clone());
    later["mapped"]["request"] = json!(2);
    push(&mut v, later.clone());
    later["mapped"]["request"] = json!(3);
    push(&mut v, later);
    let points = &check(&v)["points"];
    assert_eq!(points[0]["state"], "stale");
    assert_eq!(points[0]["reason"], "invalidated");
    assert_eq!(points[1]["state"], "rejected");
    assert_eq!(points[2]["state"], "bound");
}

#[test]
fn missing_wrong_duplicate_and_excess_frames_fail_closed() {
    for (key, bad) in [
        ("/trace/events/0/sequence", json!(0)),
        ("/trace/events/3/sequence", json!(3)),
        ("/trace/events/3/event/mapped/request", json!(4)),
        ("/trace/events/0/execution_id", json!("a".repeat(64))),
        ("/trace/event_count", json!(4)),
        ("/trace/schema", json!(true)),
        (
            "/target/connection_id",
            json!("00000000-0000-0000-0000-000000000000"),
        ),
        ("/trace/events/3/event/mapped/resolved/line", json!(0)),
        ("/trace/events/3/event/mapped/resolved/column", json!(99)),
        ("/trace/events/3/event/mapped/resolved/line", json!(3)),
        ("/trace/events/2/event/request/column", json!(0)),
        ("/trace/events/1/event/request/line", json!(4)),
        ("/trace/events/4/event/rejected/reason", json!("anything")),
    ] {
        let mut v = sample();
        *v.pointer_mut(key).unwrap() = bad;
        assert_eq!(run(&frames(&v)), Err(INVALID), "{key}");
    }
    let mut v = sample();
    v["trace"]["events"][0]["event"]["request"]["extra"] = json!(1);
    assert_eq!(run(&frames(&v)), Err(INVALID));
    for (i, from, to) in [
        (0, "\"files\":4", "\"files\":4,\"files\":4"),
        (1, "\"schema\":3", "\"schema\":3,\"schema\":3"),
        (2, "\"sequence\":1", "\"sequence\":1,\"sequence\":1"),
        (2, "\"request\":1", "\"request\":3,\"request\":1"),
    ] {
        let mut f = frames(&sample());
        assert!(f[i].contains(from));
        f[i] = f[i].replacen(from, to, 1);
        assert_eq!(run(&f), Err(INVALID));
    }
    let mut v = sample();
    for _ in 0..61 {
        push(&mut v, json!({"request":{"line":1,"column":1}}));
    }
    assert_eq!(check(&v)["points"].as_array().unwrap().len(), 64);
    push(&mut v, json!({"request":{"line":1,"column":1}}));
    assert_eq!(run(&frames(&v)), Err(INVALID));
    let mut v = sample();
    for _ in 5..256 {
        push(&mut v, json!({"pending":{"request":1}}));
    }
    assert_eq!(check(&v)["points"][0]["state"], "pending");
    push(&mut v, json!({"pending":{"request":1}}));
    assert_eq!(run(&frames(&v)), Err(INVALID));
    for (i, limit) in [32768, 65536, 65536, 2 * 1024 * 1024]
        .into_iter()
        .enumerate()
    {
        let mut f = frames(&sample());
        f[i].push_str(&" ".repeat(limit + 1 - f[i].len()));
        assert_eq!(run(&f), Err(INVALID));
    }
}

#[test]
fn rereads_original_and_saved_text_and_checks_receipts() {
    let mut v = sample();
    v["verification"]["bytes"] = json!(355);
    assert_eq!(run(&frames(&v)), Err(MISMATCH));
    let mut v = sample();
    v["observations"]["applied"]["transition_id"] = json!("0".repeat(64));
    assert_eq!(run(&frames(&v)), Err(MISMATCH));
    for offset in [3, 67] {
        let mut f = frames(&sample());
        f[3].replace_range(offset..offset + 2, "xx");
        assert_eq!(run(&f), Err(MISMATCH));
    }
}
