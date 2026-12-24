use rentgen_workbench_runtime::persistence::{process, read_refused, restore_focus, version};
use serde_json::{json, Value};

fn snapshot() -> Value {
    json!({"project_id":"11111111-1111-4111-8111-111111111111",
        "snapshot_id":"a".repeat(64),"manifest_hash":"a".repeat(64)})
}

#[test]
fn first_open_requires_a_complete_source_in_the_saved_snapshot() {
    use rentgen_workbench_runtime::persistence::initial_source;
    let valid = json!({"snapshot":snapshot(),"query":"Другой модуль",
        "source":{"snapshot":snapshot(),"layer_id":"base",
                  "relative_path":"Модули/Доставка.bsl","raw_sha256":"d".repeat(64)}});
    let check = |v: &Value| initial_source(v.to_string().as_bytes());
    assert_eq!(check(&valid), Ok(true));
    for (path, bad) in [
        ("/query", json!("a".repeat(257))),
        ("/query", json!("bad\nfilter")),
        ("/snapshot/manifest_hash", json!("c".repeat(64))),
        ("/source/snapshot/project_id", json!("not a project")),
        ("/source/layer_id", json!("")),
        ("/source/relative_path", json!("../Module.bsl")),
        ("/source/raw_sha256", json!("a".repeat(63))),
    ] {
        let mut changed = valid.clone();
        *changed.pointer_mut(path).unwrap() = bad;
        assert_eq!(check(&changed), Ok(false), "{path}");
    }
    let mut invalid = valid;
    invalid["text"] = json!("untrusted");
    assert!(check(&invalid).is_err());
    invalid["source"] = Value::Null;
    invalid.as_object_mut().unwrap().remove("text");
    assert!(check(&invalid).is_err());
    assert!(initial_source(&[0; 16385]).is_err());
}

#[test]
fn repeated_source_binds_the_filter_and_both_complete_snapshot_references() {
    use rentgen_workbench_runtime::persistence::repeat_source;
    let source = json!({"snapshot":snapshot(),"layer_id":"base",
        "relative_path":"Модули/Доставка.bsl","raw_sha256":"d".repeat(64)});
    let open = json!({"snapshot":snapshot(),"query":"Доставка","source":source});
    let check = |a: &Value, b: &Value| repeat_source(json!([a, b]).to_string().as_bytes());
    assert_eq!(check(&open, &open), Ok(true));
    for (path, value) in [
        ("/query", json!("доставка")),
        ("/source/layer_id", json!("extension")),
        ("/source/relative_path", json!("Модули/доставка.bsl")),
        ("/source/raw_sha256", json!("e".repeat(64))),
        ("/source/snapshot/manifest_hash", json!("f".repeat(64))),
        ("/snapshot/snapshot_id", json!("f".repeat(64))),
    ] {
        let mut other = open.clone();
        *other.pointer_mut(path).unwrap() = value;
        assert_eq!(check(&open, &other), Ok(false));
        assert_eq!(check(&other, &open), Ok(false));
    }
    for filter in ["a\nb".into(), "я".repeat(257)] {
        let mut invalid = open.clone();
        invalid["query"] = json!(filter);
        assert_eq!(check(&invalid, &invalid), Ok(false));
    }
    let mut invalid = open.clone();
    invalid["source"]["relative_path"] = json!("../other.bsl");
    assert_eq!(check(&invalid, &invalid), Ok(false));
    invalid["extra"] = json!(true);
    assert!(check(&open, &invalid).is_err());
    assert!(repeat_source(&[0; 32769]).is_err());
}

#[test]
fn reuse_requires_the_complete_verified_reference_and_original_document_version() {
    use rentgen_workbench_runtime::persistence::reuse_source;
    let original = json!({"snapshot":snapshot(),"layer_id":"base",
        "relative_path":"Модули/Доставка.bsl","raw_sha256":"d".repeat(64)});
    let view = json!({"snapshot":snapshot(),"requested":original,"displayed":original,
        "opened_version":1,"current_version":1});
    let check = |v: &Value| reuse_source(v.to_string().as_bytes());
    assert_eq!(check(&view), Ok(true));
    for (field, other) in [
        ("layer_id", json!("extension")),
        ("relative_path", json!("Модули/доставка.bsl")),
        ("raw_sha256", json!("b".repeat(64))),
        (
            "snapshot",
            json!({"project_id":snapshot()["project_id"],
            "snapshot_id":"b".repeat(64),"manifest_hash":"b".repeat(64)}),
        ),
    ] {
        let mut changed = view.clone();
        changed["displayed"][field] = other;
        assert_eq!(check(&changed), Ok(false));
    }
    let mut edited = view.clone();
    edited["current_version"] = json!(2);
    assert_eq!(check(&edited), Ok(false));
    for version in [0_u64, 9_007_199_254_740_992] {
        edited["opened_version"] = json!(version);
        edited["current_version"] = json!(version);
        assert_eq!(check(&edited), Ok(false));
    }
    let mut invalid = view.clone();
    invalid["snapshot"]["manifest_hash"] = json!("e".repeat(64));
    assert_eq!(check(&invalid), Ok(false));
    invalid = view.clone();
    invalid["requested"]["relative_path"] = json!("../outside.bsl");
    invalid["displayed"] = invalid["requested"].clone();
    assert_eq!(check(&invalid), Ok(false));
    invalid = view;
    invalid["trusted"] = json!(true);
    assert!(check(&invalid).is_err());
    assert!(reuse_source(&[b' '; 32769]).is_err());
}
#[test]
fn overlap_requires_a_stable_initial_read_and_preserves_one_quiet_window() {
    use rentgen_workbench_runtime::persistence::layout_overlap;
    let base = json!({"initial":true,"theia":true,"read_us":341_999,"visible_editor":true,
        "focused_before":true,"focused_after":true,"changed":false,"interrupted":false});
    let step = |v: &Value| layout_overlap(v.to_string().as_bytes());
    assert_eq!(step(&base), Ok(341));
    let mut legacy = base.clone();
    legacy.as_object_mut().unwrap().remove("visible_editor");
    assert_eq!(step(&legacy), Ok(0));
    for (us, expected) in [
        (1, 0),
        (999, 0),
        (1000, 1),
        (900_001, 900),
        (8_000_000, 900),
    ] {
        let mut v = base.clone();
        v["read_us"] = json!(us);
        assert_eq!(step(&v), Ok(expected));
    }
    for key in [
        "changed",
        "interrupted",
        "focused_before",
        "focused_after",
        "visible_editor",
    ] {
        let mut v = base.clone();
        v[key] = json!(!base[key].as_bool().unwrap());
        assert_eq!(step(&v), Ok(0));
    }
    for (key, value) in [
        ("initial", json!(false)),
        ("theia", json!(false)),
        ("read_us", json!(0)),
        ("read_us", json!(u64::MAX)),
        ("read_us", json!(1.2)),
        ("changed", Value::Null),
        ("extra", json!(true)),
    ] {
        let mut v = base.clone();
        v[key] = value;
        assert!(step(&v).is_err());
    }
    assert!(layout_overlap(&[b' '; 257]).is_err());
}

#[test]
fn first_empty_layout_gets_one_bounded_observation_and_never_overrides_input() {
    use rentgen_workbench_runtime::persistence::before_show;
    let mut frame = json!({"initial":true,"theia":true,"round":0,"empty":true,"changed":false,
        "focused":true,"interrupted":false});
    let step = |v: &Value| before_show(v.to_string().as_bytes());
    assert_eq!(step(&frame), Ok(1100));
    frame["round"] = json!(1);
    assert_eq!(step(&frame), Ok(200));
    frame["interrupted"] = json!(true);
    assert_eq!(step(&frame), Err("WORKBENCH_FOCUS_ELSEWHERE"));
    frame["interrupted"] = json!(false);
    frame["round"] = json!(2);
    assert_eq!(step(&frame), Ok(0));
    frame["empty"] = json!(false);
    frame["changed"] = json!(true);
    assert_eq!(step(&frame), Ok(200));
    frame["round"] = json!(3);
    frame["changed"] = json!(false);
    assert_eq!(step(&frame), Ok(0));
}

#[test]
fn only_initial_theia_layout_may_defer_the_first_show_and_never_indefinitely() {
    use rentgen_workbench_runtime::persistence::before_show;
    let mut frame = json!({"initial":true,"theia":true,"round":0,"focused":true,"changed":false,"interrupted":false});
    let step = |v: &Value| before_show(v.to_string().as_bytes());
    assert_eq!(step(&frame), Ok(1100));
    for key in ["initial", "theia"] {
        let mut other = frame.clone();
        other[key] = json!(false);
        assert_eq!(step(&other), Err("WORKBENCH_STATE_INVALID"));
    }
    frame["round"] = json!(1);
    assert_eq!(step(&frame), Ok(0));
    frame["focused"] = json!(false);
    assert_eq!(step(&frame), Ok(200));
    frame["focused"] = json!(true);
    frame["changed"] = json!(true);
    let mut delay = 1100;
    for round in 1..8 {
        frame["round"] = json!(round);
        delay += step(&frame).unwrap();
    }
    assert_eq!(delay, 2500);
    frame["round"] = json!(8);
    assert_eq!(step(&frame), Err("WORKBENCH_FOCUS_UNAVAILABLE"));
    frame["changed"] = json!(false);
    assert_eq!(step(&frame), Ok(0));
    frame["interrupted"] = json!(true);
    assert_eq!(step(&frame), Err("WORKBENCH_FOCUS_ELSEWHERE"));
    frame["round"] = json!(9);
    assert_eq!(step(&frame), Err("WORKBENCH_STATE_INVALID"));
    assert!(before_show(&[b' '; 257]).is_err());
}

#[test]
fn draft_restore_never_activates_a_background_or_interrupted_editor() {
    use rentgen_workbench_runtime::persistence::before_draft;
    let step = |v: &Value| before_draft(v.to_string().as_bytes());
    let mut frame = json!({"initial":true,"theia":true,"round":0,"focused":true,"changed":false,"interrupted":false});
    assert_eq!(step(&frame), Ok(Some(1100)));
    for round in 0..=8 {
        frame["round"] = json!(round);
        for (key, value) in [("focused", false), ("interrupted", true)] {
            let mut changed = frame.clone();
            changed[key] = json!(value);
            assert_eq!(step(&changed), Ok(None));
        }
    }
    frame["changed"] = json!(true);
    assert_eq!(step(&frame), Ok(None));
    frame["round"] = json!(1);
    assert_eq!(step(&frame), Ok(Some(200)));
    frame["changed"] = json!(false);
    assert_eq!(step(&frame), Ok(Some(0)));
    for (key, value) in [
        ("theia", json!(false)),
        ("initial", json!(false)),
        ("round", json!(9)),
        ("unknown", json!(null)),
    ] {
        let mut bad = frame.clone();
        bad[key] = value;
        assert_eq!(step(&bad), Err("WORKBENCH_STATE_INVALID"));
    }
    assert!(before_draft(&[b' '; 257]).is_err());
}

#[test]
fn delayed_activation_never_authorizes_a_second_show_over_the_active_editor() {
    use rentgen_workbench_runtime::persistence::wait_for_focus;
    let row = json!({"acknowledged":true,"prior_unchanged":true,"activity":false,
        "focus":{"initial":true,"focused":true,"selected":true,"interrupted":true,
            "requested":false,"active":"other","visible":"target"}});
    assert_eq!(wait_for_focus(row.to_string().as_bytes()), Ok(true));
    assert_eq!(
        restore_focus(row["focus"].to_string().as_bytes()),
        Ok("WORKBENCH_FOCUS_ELSEWHERE")
    );
    for (pointer, value) in [
        ("/acknowledged", json!(false)),
        ("/prior_unchanged", json!(false)),
        ("/activity", json!(true)),
        ("/focus/initial", json!(false)),
        ("/focus/selected", json!(false)),
        ("/focus/interrupted", json!(false)),
        ("/focus/focused", json!(false)),
        ("/focus/visible", json!("none")),
        ("/focus/visible", json!("replaced")),
        ("/focus/active", json!("target")),
        ("/focus/active", json!("none")),
        ("/focus/requested", json!(true)),
    ] {
        let mut changed = row.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        assert_eq!(
            wait_for_focus(changed.to_string().as_bytes()),
            Ok(false),
            "{pointer}"
        );
    }
    let mut malformed = row;
    malformed["uri"] = json!("ignored");
    assert!(wait_for_focus(malformed.to_string().as_bytes()).is_err());
    assert!(wait_for_focus(&[b' '; 513]).is_err());
}

#[test]
fn only_one_focus_request_on_an_uninterrupted_selected_visible_source() {
    let sample = json!({"initial":true,"focused":true,"selected":true,"interrupted":false,
        "requested":false,"active":"none","visible":"target"});
    let check = |row: &Value| restore_focus(row.to_string().as_bytes());
    assert_eq!(check(&sample), Ok("activate"));
    for (key, value, reason) in [
        ("initial", json!(false), "WORKBENCH_FOCUS_UNAVAILABLE"),
        ("focused", json!(false), "WORKBENCH_FOCUS_UNAVAILABLE"),
        ("selected", json!(false), "WORKBENCH_FOCUS_UNAVAILABLE"),
        ("interrupted", json!(true), "WORKBENCH_FOCUS_UNAVAILABLE"),
        ("requested", json!(true), "WORKBENCH_FOCUS_UNCONFIRMED"),
        ("active", json!("other"), "WORKBENCH_FOCUS_ELSEWHERE"),
        ("active", json!("replaced"), "WORKBENCH_MODEL_CHANGED"),
        ("visible", json!("none"), "WORKBENCH_NOT_VISIBLE"),
        ("visible", json!("replaced"), "WORKBENCH_MODEL_CHANGED"),
    ] {
        let mut row = sample.clone();
        row[key] = value;
        assert_eq!(check(&row), Ok(reason));
    }
    for (key, value) in [
        ("focus", json!(true)),
        ("selected", json!(1)),
        ("visible", json!("maybe")),
    ] {
        let mut row = sample.clone();
        row[key] = value;
        assert!(check(&row).is_err());
    }
    assert!(restore_focus(&[b' '; 513]).is_err());
}

#[test]
fn only_failure_of_a_project_read_invalidates_a_live_view() {
    for command in [
        "project-head",
        "source-list",
        "source-read",
        "source-batch",
        "module-source",
        "semantic-query",
        "metadata-summary",
        "metadata-object",
        "metadata-search",
        "draft-list",
        "draft-history",
        "draft-get",
        "draft-receipt",
    ] {
        for code in ["PROJECT_FORBIDDEN", "PROJECT_ACCESS_UNAVAILABLE"] {
            assert!(read_refused(command, code), "{command}");
        }
        for code in [
            "PROJECT_FORBIDDEN ",
            "SNAPSHOT_NOT_FOUND",
            "CLI_FAILED",
            "INVALID_ARGUMENT",
        ] {
            assert!(!read_refused(command, code));
        }
    }
    for command in [
        "draft-save",
        "proposal-create",
        "snapshot-git-base",
        "proposal-check",
        "proposal-test",
        "test-run-qualify",
        "test-profile-list",
        "capabilities",
        "source-read-extra",
        "",
    ] {
        assert!(!read_refused(command, "PROJECT_FORBIDDEN"), "{command}");
    }
}

#[test]
fn generations_protect_absence_contents_file_identity_and_workspace() {
    let mut header = json!({"workspace":"4".repeat(64),"expected":null,"stat":null});
    let check = |h: &Value, b: &[u8]| version(h.to_string().as_bytes(), b);
    let missing = check(&header, b"").unwrap()["version"].clone();
    let stat = json!(["17", "18446744073709551615", "1777700000000000123", "3"]);
    header["stat"] = stat.clone();
    header["expected"] = missing;
    assert_eq!(check(&header, b"abc"), Err("WORKBENCH_STATE_CONFLICT"));
    header["expected"] = Value::Null;
    let original = check(&header, b"abc").unwrap();
    header["expected"] = original["version"].clone();
    assert_eq!(check(&header, b"abc").unwrap(), original);
    assert_eq!(check(&header, b"xyz"), Err("WORKBENCH_STATE_CONFLICT"));
    for col in 0..3 {
        let mut newer = header.clone();
        newer["stat"][col] = json!("2");
        assert_eq!(check(&newer, b"abc"), Err("WORKBENCH_STATE_CONFLICT"));
    }
    header["workspace"] = json!("5".repeat(64));
    assert_eq!(check(&header, b"abc"), Err("WORKBENCH_STATE_CONFLICT"));
    header["workspace"] = json!("4".repeat(64));
    header["stat"] = Value::Null;
    assert_eq!(check(&header, b""), Err("WORKBENCH_STATE_CONFLICT"));
    assert_eq!(check(&header, b"abc"), Err("WORKBENCH_STATE_INVALID"));
    header["stat"] = stat;
    assert_eq!(check(&header, b""), Err("WORKBENCH_STATE_INVALID"));
    header["stat"][3] = json!("18000");
    assert_eq!(check(&header, b""), Err("WORKBENCH_STATE_CONFLICT"));
    assert_eq!(check(&header, b"abc"), Err("WORKBENCH_STATE_INVALID"));
    assert!(check(&header, &[0u8; 18000]).is_err());
    header["stat"][3] = json!("3");
    header["expected"] = json!("unbound");
    assert_eq!(check(&header, b"abc"), Err("WORKBENCH_STATE_INVALID"));
    header["expected"] = Value::Null;
    header["stat"][0] = json!("not-a-device");
    assert_eq!(check(&header, b"abc"), Err("WORKBENCH_STATE_INVALID"));
    assert!(version(&[b' '; 513], b"").is_err());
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
