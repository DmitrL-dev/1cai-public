use rentgen_workbench_runtime::persistence::process;
use serde_json::{json, Value};

fn snapshot() -> Value {
    json!({"project_id":"11111111-1111-4111-8111-111111111111",
        "snapshot_id":"a".repeat(64),"manifest_hash":"a".repeat(64)})
}
fn sample() -> Value {
    json!({"schema":1,"profile_hash":"b".repeat(64),"snapshot":snapshot(),"query":"Клиент",
       "selection":{"kind":"source","ref":{"snapshot":snapshot(),"layer_id":"base",
           "relative_path":"Catalogs/Клиенты/Ext/Module.bsl","raw_sha256":"e".repeat(64)}}})
}
fn command(op: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({"op":op,"workspace":"4".repeat(64)})).unwrap()
}
fn save(state: &Value) -> String {
    process(&command("save"), state.to_string().as_bytes()).unwrap()["record"]
        .as_str()
        .unwrap()
        .to_owned()
}
#[test]
fn descriptor_round_trip_and_explicit_reset_are_distinct() {
    let mut s = sample();
    let mut d = sample();
    d["selection"] =
        json!({"kind":"draft","draft_id":"22222222-2222-4222-8222-222222222222","revision":7});
    let mut empty = sample();
    empty["selection"] = Value::Null;
    empty["snapshot"] = Value::Null;
    s["query"] = json!("🛠".repeat(256));
    for input in [empty, s, d] {
        let raw = save(&input);
        assert_eq!(
            process(&command("load"), raw.as_bytes()).unwrap()["state"],
            input
        );
    }
    let clear = process(&command("clear"), b"").unwrap();
    let bytes = clear["record"].as_str().unwrap().as_bytes();
    assert_eq!(
        process(&command("load"), bytes).unwrap(),
        json!({"state":null})
    );
    assert!(process(&command("clear"), bytes).is_err());
    assert!(process(&command("save"), b"null").is_err());
}

#[test]
fn never_recover_mixed_or_unbounded_state() {
    let mut data = sample();
    data["selection"]["ref"]["snapshot"]["snapshot_id"] = json!("3".repeat(64));
    data["selection"]["ref"]["snapshot"]["manifest_hash"] = json!("3".repeat(64));
    let mut extra = sample();
    extra["selection"]["token"] = json!("unexpected");
    let mut query = sample();
    query["query"] = json!("a".repeat(257));
    let mut invalid = sample();
    invalid["selection"] =
        json!({"kind":"draft","draft_id":"22222222-2222-4222-8222-222222222222","revision":0});
    for item in [data, extra, query, invalid] {
        assert!(process(&command("save"), item.to_string().as_bytes()).is_err());
    }
    let raw = save(&sample());
    let swapped = json!({"op":"load","workspace":"5".repeat(64)});
    assert!(process(swapped.to_string().as_bytes(), raw.as_bytes()).is_err());
    for bad in [
        raw.replace("Клиент", "Банк"),
        raw.replacen("{", r#"{"schema":1,"#, 1),
        raw.replace("Module.bsl", "Other.bsl"),
        raw.replace("checksum", "digest"),
        raw[..raw.len() - 1].to_owned(),
        " ".repeat(16 * 1024 + 513),
    ] {
        assert_eq!(
            process(&command("load"), bad.as_bytes()),
            Err("WORKBENCH_STATE_INVALID")
        );
    }
}
