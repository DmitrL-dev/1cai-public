//! The expected trial is handwritten. In particular, steps 8 and 9 have
//! different intermediate stock but identical decisions and movements.
use rentgen_posting_core::{
    replay,
    trial::{preview, verified_copy},
    MAX_OPERATION, MAX_REPORT, MAX_SCENARIO,
};
use serde_json::{json, to_value, to_vec, Value};
use sha2::{Digest, Sha256};

const INPUT: &[u8] = include_bytes!("../fixtures/expense.json");
const EXPECTED: &[u8] = include_bytes!("../fixtures/trial-expected.json");
const CHANGE: &[u8] = include_bytes!("../fixtures/trial.json");

fn edit(step: usize, line: usize, new_milli: i64) -> Vec<u8> {
    to_vec(&json!({"step":step, "line":line, "new_milli":new_milli})).unwrap()
}

#[track_caller]
fn trial(input: &[u8], change: &[u8]) -> Value {
    to_value(preview(input, change).unwrap()).unwrap()
}

#[test]
fn exact_depletion_changes_the_later_post_and_the_target_of_its_reversal() {
    let expected: Value = serde_json::from_slice(EXPECTED).unwrap();
    assert_eq!(trial(INPUT, CHANGE), expected);
    // A different layout and field order must give the same canonical hashes.
    let reordered: Value = serde_json::from_slice(INPUT).unwrap();
    assert_eq!(
        trial(&to_vec(&reordered).unwrap(), &edit(6, 3, 47500)),
        expected
    );

    // Same SKU and same resulting total, but a different line was changed.
    let other = trial(INPUT, &edit(6, 2, 57500));
    assert_eq!(other["line"], 2);
    assert_eq!(other["old_milli"], 60000);
    assert_eq!(other["trial_requested_milli"], 107500);
    assert_eq!(other["steps"], expected["steps"]);
    assert_ne!(other["trial_sha256"], expected["trial_sha256"]);
}

#[test]
fn exported_scenario_is_the_exact_accepted_alternative_even_with_a_later_refusal() {
    let out = verified_copy(INPUT, EXPECTED).unwrap();
    let meta: Value = serde_json::from_slice(EXPECTED).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(out.as_bytes())),
        meta["trial_sha256"].as_str().unwrap()
    );
    let mut original = replay(INPUT).unwrap();
    let copy = replay(out.as_bytes()).unwrap();
    assert_eq!(copy.trace.steps[5].status, "OK");
    assert_eq!(copy.trace.steps[6].status, "STALE_REVISION");
    assert_eq!(copy.trace.steps[9].movements[0].delta_milli, 107500);
    assert_eq!(
        copy.trace.steps[9].balances,
        original.trace.steps[9].balances
    );
    original.scenario.commands[5].lines[2].milli = 47500;
    assert_eq!(copy.scenario, original.scenario);
    assert_eq!(to_vec(&copy.scenario).unwrap(), out.as_bytes());
    // The other duplicate SKU gives identical decisions but a different file.
    let other = trial(INPUT, &edit(6, 2, 57500));
    let second = verified_copy(INPUT, &to_vec(&other).unwrap()).unwrap();
    assert_ne!(out, second);
    let second_report = replay(second.as_bytes()).unwrap();
    let lines = &second_report.scenario.commands[5].lines;
    assert_eq!((lines[1].milli, lines[2].milli), (57500, 50000));
}

#[test]
fn copy_rechecks_the_original_even_if_the_target_hash_is_identical() {
    let mut original: Value = serde_json::from_slice(INPUT).unwrap();
    let reordered = to_vec(&original).unwrap();
    let receipt = trial(INPUT, CHANGE);
    let pretty = serde_json::to_vec_pretty(&receipt).unwrap();
    assert_eq!(
        verified_copy(&reordered, &pretty),
        verified_copy(INPUT, EXPECTED)
    );
    original["commands"][5]["lines"][2]["milli"] = json!(51000);
    let changed = to_vec(&original).unwrap();
    let updated = trial(&changed, CHANGE);
    assert_eq!(updated["trial_sha256"], receipt["trial_sha256"]);
    assert_ne!(updated["scenario_sha256"], receipt["scenario_sha256"]);
    assert_eq!(verified_copy(&changed, EXPECTED), Err("TRIAL_MISMATCH"));
    let mut forged = updated;
    forged["scenario_sha256"] = receipt["scenario_sha256"].clone();
    assert_eq!(
        verified_copy(&changed, &to_vec(&forged).unwrap()),
        Err("TRIAL_MISMATCH")
    );
}

#[test]
fn export_requires_the_whole_review_including_decisions_and_reversal_links() {
    let review = trial(INPUT, CHANGE);
    for (pointer, replacement) in [
        ("/schema", json!("rentgen.expense.trial/2")),
        ("/trial_sha256", json!("0".repeat(64))),
        ("/source_sha256", json!("0".repeat(64))),
        ("/steps/0/after/decision", json!(93)),
        ("/steps/1/after/status", json!("OK")),
        ("/steps/2/after/reverses_step", json!(7)),
        ("/steps/2/after/movements/0/delta_milli", json!(7500)),
        ("/balances/0/after_milli", json!(1)),
    ] {
        let mut altered = review.clone();
        *altered.pointer_mut(pointer).unwrap() = replacement;
        assert_eq!(
            verified_copy(INPUT, &to_vec(&altered).unwrap()),
            Err("TRIAL_MISMATCH"),
            "{pointer}"
        );
    }
    let refused = trial(INPUT, &edit(6, 3, 47501));
    assert_eq!(
        verified_copy(INPUT, &to_vec(&refused).unwrap()),
        Err("TRIAL_REFUSED")
    );
    let mut missing = review.clone();
    missing["steps"][0]["before"]
        .as_object_mut()
        .unwrap()
        .remove("reverses_step");
    let mut extra = review.clone();
    extra["steps"][0]["after"]["extra"] = json!(false);
    let duplicate = format!(
        "{{\"step\":6,{}",
        &serde_json::to_string(&review).unwrap()[1..]
    );
    for bad in [
        to_vec(&missing).unwrap(),
        to_vec(&extra).unwrap(),
        duplicate.into_bytes(),
        CHANGE.to_vec(),
        vec![b' '; MAX_REPORT + 1],
    ] {
        assert_eq!(verified_copy(INPUT, &bad), Err("INVALID_TRIAL"));
    }
    assert_eq!(verified_copy(b"{}", EXPECTED), Err("INVALID_SCENARIO"));
}

#[test]
fn another_shortage_is_a_result_and_each_trial_starts_from_the_original() {
    let mut refused: Value = serde_json::from_slice(EXPECTED).unwrap();
    refused["trial_sha256"] =
        json!("b511c7f676747739f9a75ab2ee75b6c2e9bbd797fe2a68d2afe7783578d06e67");
    refused["new_milli"] = json!(47501);
    refused["trial_requested_milli"] = json!(107501);
    refused["steps"].as_array_mut().unwrap().truncate(1);
    refused["steps"][0]["after"] = refused["steps"][0]["before"].clone();
    let input = INPUT.to_vec();
    let change = edit(6, 3, 47501);
    assert_eq!(trial(&input, &change), refused);
    assert_eq!(
        trial(&input, CHANGE),
        serde_json::from_slice::<Value>(EXPECTED).unwrap()
    );
    assert_eq!(trial(&input, &change), refused);
    assert_eq!(input, INPUT);
    assert_eq!(change, edit(6, 3, 47501));
}

#[test]
fn a_link_change_alone_keeps_the_cancellation_in_the_output() {
    let input =
        br#"{"schema":"rentgen.expense/1","warehouse":"W","opening":[{"sku":"A","milli":5}],
        "commands":[
            {"op":"post","document":"D","expected_revision":0,"lines":[{"sku":"A","milli":6}]},
            {"op":"post","document":"D","expected_revision":0,"lines":[{"sku":"A","milli":5}]},
            {"op":"cancel","document":"D","expected_revision":1,"lines":[]}
        ]}"#;
    let result = trial(input, &edit(1, 1, 5));
    let steps = result["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 3);
    let reversal = |origin: usize| {
        json!({"status":"OK","decision":112,"revision":2,"posted":false,
               "movements":[{"sku":"A","delta_milli":5}],"reverses_step":origin})
    };
    assert_eq!(
        steps[2],
        json!({"step":3,"document":"D","op":"cancel","before":reversal(2),"after":reversal(1)})
    );
}

#[test]
fn a_new_shortage_in_another_document_can_change_the_final_stock() {
    let input = br#"{"schema":"rentgen.expense/1","warehouse":"W",
        "opening":[{"sku":"Z","milli":10},{"sku":"A","milli":0}],
        "commands":[
            {"op":"post","document":"D","expected_revision":0,"lines":[{"sku":"Z","milli":11}]},
            {"op":"post","document":"E","expected_revision":0,"lines":[{"sku":"Z","milli":10}]},
            {"op":"cancel","document":"E","expected_revision":1,"lines":[]}
        ]}"#;
    let result = trial(input, &edit(1, 1, 6));
    assert_eq!(result["available_milli"], 10);
    assert_eq!(result["steps"][1]["after"]["status"], "INSUFFICIENT_STOCK");
    assert_eq!(result["steps"][2]["before"]["reverses_step"], 2);
    assert_eq!(
        result["steps"][2]["after"],
        json!({"status":"STALE_REVISION","decision":68,"revision":0,"posted":false,
               "movements":[],"reverses_step":null})
    );
    assert_eq!(
        result["balances"],
        json!([{"sku":"Z","before_milli":10,"after_milli":4},
               {"sku":"A","before_milli":0,"after_milli":0}])
    );
}

#[test]
fn last_step_and_last_line_accept_both_quantity_bounds() {
    let mut commands =
        vec![json!({"op":"cancel","document":"E","expected_revision":0,"lines":[]}); 63];
    let mut lines = vec![json!({"sku":"S","milli":1}); 32];
    lines[31]["milli"] = json!(2);
    commands.push(json!({"op":"post","document":"D","expected_revision":0,"lines":lines}));
    let input = to_vec(&json!({"schema":"rentgen.expense/1","warehouse":"W",
        "opening":[{"sku":"S","milli":32}],"commands":commands}))
    .unwrap();
    let exact = trial(&input, &edit(64, 32, 1));
    assert_eq!(exact["steps"].as_array().unwrap().len(), 1);
    assert_eq!(exact["steps"][0]["step"], 64);
    assert_eq!(exact["steps"][0]["after"]["status"], "OK");
    assert_eq!(exact["balances"][0]["after_milli"], 0);
    let text = verified_copy(&input, &to_vec(&exact).unwrap()).unwrap();
    assert_eq!(
        replay(text.as_bytes()).unwrap().scenario.commands[63].lines[31].milli,
        1
    );
    let large = trial(&input, &edit(64, 32, 999_999_999_999));
    assert_eq!(large["requested_milli"], 33);
    assert_eq!(large["trial_requested_milli"], 1_000_000_000_030_i64);
    assert_eq!(large["steps"][0]["after"]["status"], "INSUFFICIENT_STOCK");
}

#[test]
fn only_an_actual_stock_rejection_can_be_retried() {
    for step in [1, 2, 3, 4, 5, 7, 8, 9, 10] {
        assert_eq!(
            preview(INPUT, &edit(step, 1, 1)).err(),
            Some("TRIAL_UNAVAILABLE"),
            "step {step}"
        );
    }
    for (step, line, amount) in [
        (0, 3, 1),
        (11, 3, 1),
        (65, 3, 1),
        (6, 0, 1),
        (6, 4, 1),
        (6, 33, 1),
        (6, 3, -1),
        (6, 3, 0),
        (6, 3, 50000),
        (6, 3, 1_000_000_000_000),
    ] {
        assert_eq!(
            preview(INPUT, &edit(step, line, amount)).err(),
            Some("INVALID_TRIAL")
        );
    }
}

#[test]
fn both_inputs_are_strict_and_the_entire_scenario_is_checked() {
    for raw in [
        r#"[6,3,47500]"#,
        r#"{"step":6,"line":3}"#,
        r#"{"step":6,"line":3,"new_milli":47500,"sku":"CABLE"}"#,
        r#"{"step":6,"line":3,"line":3,"new_milli":47500}"#,
        r#"{"step":6,"line":3,"new_milli":47500.0}"#,
        r#"{"step":6,"line":3,"new_milli":475e2}"#,
        r#"{"step":"6","line":3,"new_milli":47500}"#,
        r#"{"step":6,"line":3,"new_milli":47500}{}"#,
    ] {
        assert_eq!(
            preview(INPUT, raw.as_bytes()).err(),
            Some("INVALID_TRIAL"),
            "{raw}"
        );
    }
    let mut change = CHANGE.to_vec();
    change.resize(MAX_OPERATION, b' ');
    assert!(preview(INPUT, &change).is_ok());
    change.push(b' ');
    assert_eq!(preview(INPUT, &change).err(), Some("INVALID_TRIAL"));
    let mut bad: Value = serde_json::from_slice(INPUT).unwrap();
    bad["commands"][9]["expected_revision"] = json!(65);
    let mut long = INPUT.to_vec();
    long.resize(MAX_SCENARIO + 1, b' ');
    for input in [long, to_vec(&bad).unwrap(), vec![0xff]] {
        assert_eq!(preview(&input, CHANGE).err(), Some("INVALID_SCENARIO"));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn cli_reads_files_or_one_stream_and_preserves_both_original_files() {
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Files(PathBuf);
    impl Drop for Files {
        fn drop(&mut self) {
            for file in ["scenario.json", "change.json"] {
                let _ = fs::remove_file(self.0.join(file));
            }
            let _ = fs::remove_dir(&self.0);
        }
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("expense-trial-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let files = Files(dir);
    fs::write(files.0.join("scenario.json"), INPUT).unwrap();
    fs::write(files.0.join("change.json"), CHANGE).unwrap();
    let run = |args: &[&str], input: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rentgen-expense"))
            .args(args)
            .current_dir(&files.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(fs::read(files.0.join("scenario.json")).unwrap(), INPUT);
        assert_eq!(fs::read(files.0.join("change.json")).unwrap(), CHANGE);
        assert_eq!(fs::read_dir(&files.0).unwrap().count(), 2);
        output
    };

    // All strings in the fixed fixture are space-free. Preserve field order.
    let mut wire: Vec<u8> = EXPECTED
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    wire.push(b'\n');
    for (scenario, change, input) in [
        ("scenario.json", "change.json", b"".as_slice()),
        ("-", "change.json", INPUT),
        ("scenario.json", "-", CHANGE),
    ] {
        let output = run(&["trial", scenario, change], input);
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());
        assert_eq!(output.stdout, wire);
    }
    let copy = run(&["trial-copy", "scenario.json", "-"], &wire);
    assert!(copy.status.success() && copy.stderr.is_empty());
    assert_eq!(
        copy.stdout,
        verified_copy(INPUT, EXPECTED).unwrap().as_bytes()
    );
    let reopened = run(&["run", "-"], &copy.stdout);
    assert!(reopened.status.success() && reopened.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&reopened.stdout).unwrap()["trace"]["steps"][6]["status"],
        "STALE_REVISION"
    );
    for (args, input, error) in [
        (
            ["trial-copy", "scenario.json", "-"],
            to_vec(&trial(INPUT, &edit(6, 3, 47501))).unwrap(),
            "TRIAL_REFUSED",
        ),
        (
            ["trial-copy", "scenario.json", "change.json"],
            Vec::new(),
            "INVALID_TRIAL",
        ),
        (
            ["trial-copy", "-", "-"],
            Vec::new(),
            "USAGE: rentgen-expense --help",
        ),
        (
            ["trial", "scenario.json", "-"],
            edit(6, 3, 50000),
            "INVALID_TRIAL",
        ),
        (
            ["trial", "scenario.json", "-"],
            edit(7, 1, 1),
            "TRIAL_UNAVAILABLE",
        ),
        (
            ["trial", "-", "change.json"],
            b"{}".to_vec(),
            "INVALID_SCENARIO",
        ),
        (
            ["trial", "-", "-"],
            Vec::new(),
            "USAGE: rentgen-expense --help",
        ),
    ] {
        let output = run(&args, &input);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, format!("{error}\n").as_bytes());
    }
    #[cfg(target_os = "linux")]
    {
        let output = run(&["journal", "trial", "scenario.json", "change.json"], b"");
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(output.stderr.starts_with(b"USAGE: journal "));
    }
}
