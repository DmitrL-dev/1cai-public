use rentgen_posting_core::{
    backup_impact::{preview, verify},
    MAX_REPORT, MAX_SCENARIO,
};
use serde_json::{json, to_value, to_vec, Value};

// The scenario carries no backup bytes. These are distinct, syntactically valid labels.
const BASE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const CURRENT: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
const SCENARIO: &[u8] = br#"{
    "schema":"rentgen.expense/1","warehouse":"W",
    "opening":[{"sku":"Z","milli":10},{"sku":"A","milli":9}],
    "commands":[
        {"op":"post","document":"D","expected_revision":0,
         "lines":[{"sku":"A","milli":3},{"sku":"Z","milli":2},{"sku":"Z","milli":3}]},
        {"op":"post","document":"D","expected_revision":1,"lines":[{"sku":"Z","milli":1}]},
        {"op":"cancel","document":"D","expected_revision":1,"lines":[]},
        {"op":"post","document":"D","expected_revision":2,"lines":[{"sku":"A","milli":4}]},
        {"op":"post","document":"E","expected_revision":0,"lines":[{"sku":"A","milli":6}]}
    ]
}"#;

fn extended() -> Value {
    // Step 1 issued 5 Z and 3 A. The failed repost at 2 cannot replace it.
    json!({
        "schema":"rentgen.expense.backup-comparison/1","warehouse":"W",
        "base_sha256":BASE,"current_sha256":CURRENT,
        "base_entries":1,"current_entries":5,"status":"extended",
        "missing":[
            {"step":2,"document":"D","op":"post","revision":1,"status":"ALREADY_POSTED","posted":true},
            {"step":3,"document":"D","op":"cancel","revision":2,"status":"OK","posted":false},
            {"step":4,"document":"D","op":"post","revision":3,"status":"OK","posted":true},
            {"step":5,"document":"E","op":"post","revision":0,"status":"INSUFFICIENT_STOCK","posted":false}
        ],
        "register":{
            "schema":"rentgen.expense.register/1","warehouse":"W",
            "after":1,"through":5,"opening_count":2,"posted":1,"cancelled":1,"rejected":2,
            "balances":[
                {"sku":"Z","opening_milli":5,"issued_milli":0,"returned_milli":5,"closing_milli":10},
                {"sku":"A","opening_milli":6,"issued_milli":4,"returned_milli":3,"closing_milli":5}
            ],
            "movements":[
                {"step":3,"document":"D","revision":2,"op":"cancel","sku":"Z","delta_milli":5,"reverses_step":1},
                {"step":3,"document":"D","revision":2,"op":"cancel","sku":"A","delta_milli":3,"reverses_step":1},
                {"step":4,"document":"D","revision":3,"op":"post","sku":"A","delta_milli":-4,"reverses_step":null}
            ]
        }
    })
}

fn identical(entries: usize) -> Value {
    json!({
        "schema":"rentgen.expense.backup-comparison/1","warehouse":"W",
        "base_sha256":BASE,"current_sha256":BASE,
        "base_entries":entries,"current_entries":entries,"status":"identical",
        "missing":[],"register":null
    })
}

#[track_caller]
fn check(scenario: &[u8], mut expected: Value) {
    let after = expected["base_entries"].as_u64().unwrap() as usize;
    let verified = verify(scenario, &to_vec(&expected).unwrap()).unwrap();
    assert_eq!(to_value(verified).unwrap(), expected);
    for field in ["schema", "base_sha256", "current_sha256"] {
        expected.as_object_mut().unwrap().remove(field).unwrap();
    }
    assert_eq!(
        to_value(preview(scenario, after).unwrap()).unwrap(),
        expected
    );
}

#[test]
fn absolute_steps_keep_rejections_and_reversals_before_the_boundary() {
    check(SCENARIO, extended());
}

#[test]
fn one_rejection_extends_the_history_without_moving_stock() {
    let scenario = br#"{"schema":"rentgen.expense/1","warehouse":"W",
        "opening":[{"sku":"Z","milli":10}],
        "commands":[{"op":"cancel","document":"D","expected_revision":0,"lines":[]}]}"#;
    // Keep the field order of the compact compare-backups wire response.
    let wire = [
        r#"{"schema":"rentgen.expense.backup-comparison/1","warehouse":"W","base_sha256":""#,
        BASE,
        r#"","current_sha256":""#,
        CURRENT,
        r#"","base_entries":0,"current_entries":1,"status":"extended","#,
        r#""missing":[{"step":1,"document":"D","op":"cancel","revision":0,"status":"NOT_POSTED","posted":false}],"#,
        r#""register":{"schema":"rentgen.expense.register/1","warehouse":"W","#,
        r#""after":0,"through":1,"opening_count":1,"posted":0,"cancelled":0,"rejected":1,"#,
        r#""balances":[{"sku":"Z","opening_milli":10,"issued_milli":0,"returned_milli":0,"closing_milli":10}],"#,
        r#""movements":[]}}"#,
    ]
    .concat();
    check(scenario, serde_json::from_str(&wire).unwrap());
    let verified = verify(scenario, wire.as_bytes()).unwrap();
    assert_eq!(to_vec(&verified).unwrap(), wire.as_bytes());
}

#[test]
fn identical_copies_have_no_register_even_for_an_empty_history() {
    let empty = br#"{"schema":"rentgen.expense/1","warehouse":"W",
        "opening":[{"sku":"Z","milli":10}],"commands":[]}"#;
    for (input, n) in [(empty.as_slice(), 0), (SCENARIO, 5)] {
        check(input, identical(n));
        for after in [n + 1, usize::MAX] {
            assert_eq!(preview(input, after).err(), Some("INVALID_RANGE"));
        }
    }
}

#[track_caller]
fn refused(input: &Value, error: &str) {
    assert_eq!(
        verify(SCENARIO, &to_vec(input).unwrap()).err(),
        Some(error),
        "{input}"
    );
}

#[test]
fn pins_must_be_lowercase_hex_and_equal_exactly_for_identical_copies() {
    for key in ["base_sha256", "current_sha256"] {
        for bad in [
            BASE[1..].to_owned(),
            format!("{BASE}0"),
            BASE.to_uppercase(),
            format!("g{}", &BASE[1..]),
        ] {
            let mut input = extended();
            input[key] = json!(bad);
            refused(&input, "INVALID_COMPARISON");
        }
    }
    let mut same = identical(5);
    same["current_sha256"] = json!(CURRENT);
    refused(&same, "COMPARISON_MISMATCH");
    let mut longer = extended();
    longer["current_sha256"] = json!(BASE);
    refused(&longer, "COMPARISON_MISMATCH");
}

#[test]
fn every_step_and_register_detail_is_checked_against_the_scenario() {
    for (path, replacement) in [
        ("/warehouse", json!("OTHER")),
        ("/base_entries", json!(0)),
        ("/current_entries", json!(4)),
        ("/status", json!("identical")),
        ("/missing/0/posted", json!(false)),
        ("/missing/0/status", json!("STALE_REVISION")),
        ("/missing/1/step", json!(2)),
        ("/missing/2/revision", json!(1)),
        ("/missing/3/document", json!("D")),
        ("/register/rejected", json!(1)),
        ("/register/balances/0/closing_milli", json!(9)),
        ("/register/movements/0/reverses_step", json!(2)),
        ("/register/movements/2/delta_milli", json!(-3)),
    ] {
        let mut bad = extended();
        *bad.pointer_mut(path).unwrap() = replacement;
        refused(&bad, "COMPARISON_MISMATCH");
    }
    let mut reordered = extended();
    let rows = reordered["missing"].as_array_mut().unwrap();
    rows.swap(0, 1);
    refused(&reordered, "COMPARISON_MISMATCH");
    let mut shorter = extended();
    shorter["missing"].as_array_mut().unwrap().pop().unwrap();
    refused(&shorter, "COMPARISON_MISMATCH");
    let mut changed: Value = serde_json::from_slice(SCENARIO).unwrap();
    changed["commands"][0]["lines"][1]["milli"] = json!(1);
    assert_eq!(
        verify(&to_vec(&changed).unwrap(), &to_vec(&extended()).unwrap()).err(),
        Some("COMPARISON_MISMATCH")
    );
}

#[test]
fn duplicate_and_unknown_fields_are_rejected_at_every_level() {
    let input = extended().to_string();
    for field in [
        r#""base_entries":1"#,
        r#""step":2"#,
        r#""through":5"#,
        r#""issued_milli":4"#,
        r#""reverses_step":null"#,
    ] {
        let duplicate = input.replacen(field, &format!("{field},{field}"), 1);
        assert_ne!(duplicate, input);
        assert_eq!(
            verify(SCENARIO, duplicate.as_bytes()).err(),
            Some("INVALID_COMPARISON")
        );
    }
    for path in [
        "",
        "/missing/0",
        "/register",
        "/register/balances/0",
        "/register/movements/0",
    ] {
        let mut bad = extended();
        bad.pointer_mut(path).unwrap()["uid"] = json!(1);
        refused(&bad, "INVALID_COMPARISON");
    }
    let mut schema = extended();
    schema["schema"] = json!("rentgen.expense.backup-comparison/2");
    refused(&schema, "INVALID_COMPARISON");
}

#[test]
fn positional_arrays_and_omitted_nulls_cannot_stand_in_for_named_fields() {
    for (path, fields) in [
        ("", "schema warehouse base_sha256 current_sha256 base_entries current_entries status missing register"),
        ("/missing/0", "step document op revision status posted"),
        ("/register", "schema warehouse after through opening_count posted cancelled rejected balances movements"),
        ("/register/balances/0", "sku opening_milli issued_milli returned_milli closing_milli"),
        ("/register/movements/0", "step document revision op sku delta_milli reverses_step"),
    ] {
        let mut bad = extended();
        let record = bad.pointer_mut(path).unwrap();
        let values = fields
            .split_ascii_whitespace()
            .map(|key| record.get(key).unwrap().clone())
            .collect();
        *record = Value::Array(values);
        refused(&bad, "INVALID_COMPARISON");
    }
    let mut same = identical(5);
    same.as_object_mut().unwrap().remove("register").unwrap();
    refused(&same, "INVALID_COMPARISON");
    let mut bad = extended();
    bad["register"]["movements"][2]
        .as_object_mut()
        .unwrap()
        .remove("reverses_step")
        .unwrap();
    refused(&bad, "INVALID_COMPARISON");
}

#[test]
fn a_comparison_cannot_reverse_the_range_or_exceed_the_history_limit() {
    let mut reversed = extended();
    reversed["base_entries"] = json!(6);
    refused(&reversed, "INVALID_COMPARISON");
    refused(&identical(65), "INVALID_COMPARISON");
    let mut oversized = extended();
    let missing = oversized["missing"].as_array_mut().unwrap();
    missing.resize(65, missing[0].clone());
    refused(&oversized, "INVALID_COMPARISON");
}

#[test]
fn both_inputs_have_independent_byte_limits_and_require_a_single_json_value() {
    let input = to_vec(&extended()).unwrap();
    let mut oversized = input.clone();
    oversized.resize(MAX_REPORT, b' ');
    assert!(verify(SCENARIO, &oversized).is_ok());
    oversized.push(b' ');
    assert_eq!(
        verify(SCENARIO, &oversized).err(),
        Some("INVALID_COMPARISON")
    );
    let mut scenario = SCENARIO.to_vec();
    scenario.resize(MAX_SCENARIO, b' ');
    check(&scenario, extended());
    scenario.push(b' ');
    let mut trailing = SCENARIO.to_vec();
    trailing.extend_from_slice(b"{}");
    let mut positional: Value = serde_json::from_slice(SCENARIO).unwrap();
    positional["commands"][0]["lines"][0] = json!(["A", 3]);
    let duplicate = std::str::from_utf8(SCENARIO).unwrap().replacen(
        r#""milli":3"#,
        r#""milli":3,"milli":3"#,
        1,
    );
    for bad in [
        scenario,
        trailing,
        to_vec(&positional).unwrap(),
        duplicate.into_bytes(),
        vec![0xff],
    ] {
        assert!(preview(&bad, 1).is_err());
        assert!(verify(&bad, &input).is_err());
    }
    for bad in [b"".as_slice(), b"{", b"null", b"{}{}", &[0xff]] {
        assert_eq!(verify(SCENARIO, bad).err(), Some("INVALID_COMPARISON"));
    }
}
