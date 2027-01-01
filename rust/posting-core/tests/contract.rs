//! Exercise the Cargo-built command against the hand-written report.
#![cfg(not(target_arch = "wasm32"))]

use rentgen_posting_core::{compare, replay, MAX_REPORT, MAX_SCENARIO};
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

const INPUT_FILE: &str = "fixtures/expense.json";
const REPORT_FILE: &str = "fixtures/expected.json";
const INPUT: &[u8] = include_bytes!("../fixtures/expense.json");
const REPORT: &[u8] = include_bytes!("../fixtures/expected.json");

fn cli(args: &[&str], stdin: &[u8], code: i32, stderr: &str) -> Vec<u8> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rentgen-expense"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(code), "{args:?}");
    assert_eq!(output.stderr, stderr.as_bytes(), "{args:?}");
    output.stdout
}

fn comparison(args: &[&str], stdin: &[u8], path: Option<&str>) {
    let code = if path.is_some() { 1 } else { 0 };
    let expected = json!({"matched": path.is_none(), "path": path});
    let output = cli(args, stdin, code, "");
    assert_eq!(output, format!("{expected}\n").as_bytes());
}

fn observed(report: &[u8], path: Option<&str>) {
    let result = compare(INPUT, report).unwrap();
    assert_eq!(result.matched, path.is_none());
    assert_eq!(result.path.as_deref(), path);
    comparison(&["compare", INPUT_FILE, "-"], report, path);
}

fn parse(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap()
}

#[test]
fn cli_checks_the_receipt_with_separate_scenario_and_never_accepts_two_stdin_inputs() {
    let description = parse(&cli(&["describe"], b"", 0, ""));
    let raw = cli(&["attest", "-"], INPUT, 0, "");
    assert_eq!(raw, cli(&["attest", INPUT_FILE], b"", 0, ""));
    let mut receipt = parse(&raw);
    assert_eq!(receipt["application"], description);
    let verify = ["verify-receipt", INPUT_FILE, "-"];
    assert_eq!(parse(&cli(&verify, &raw, 0, "")), json!({"matched":true}));
    let reordered = serde_json::to_vec_pretty(&receipt).unwrap();
    assert_eq!(cli(&verify, &reordered, 0, ""), b"{\"matched\":true}\n");
    receipt["decisions"][5] = json!(92);
    rejected(&verify, receipt.to_string().as_bytes(), "RECEIPT_MISMATCH");
    receipt["schema"] = json!("rentgen.expense.receipt/1");
    rejected(
        &verify,
        receipt.to_string().as_bytes(),
        "UNSUPPORTED_RECEIPT",
    );
    rejected(&verify, REPORT, "INVALID_RECEIPT");
    rejected(&["attest", "-"], REPORT, "INVALID_SCENARIO");
    rejected(
        &["verify-receipt", "-", "-"],
        b"",
        "USAGE: rentgen-expense --help",
    );
}

#[test]
fn cli_compares_only_the_embedded_rule_and_rejects_previous_answers() {
    let command = "compare-stock-rule";
    let raw = cli(&[command, INPUT_FILE], b"", 0, "");
    assert_eq!(raw, cli(&[command, "-"], INPUT, 0, ""));
    let baseline = parse(&raw);
    assert_eq!(baseline["schema"], "rentgen.expense.stock-rule/1");
    assert_eq!(baseline["first"], Value::Null);
    assert_eq!(baseline["balance_changes"], json!([]));
    assert_eq!(baseline["steps"], 10);
    let mut variant = parse(INPUT);
    variant["commands"][5]["lines"][2]["milli"] = json!(47500);
    let answer = cli(
        &[command, "-"],
        &serde_json::to_vec(&variant).unwrap(),
        0,
        "",
    );
    let changed = parse(&answer);
    assert_eq!(changed["source_sha256"], baseline["source_sha256"]);
    assert_ne!(changed["scenario_sha256"], baseline["scenario_sha256"]);
    assert_eq!(
        changed["first"]["edited"],
        parse(REPORT)["trace"]["steps"][5]
    );
    rejected(&[command, "-"], &answer, "INVALID_SCENARIO");
    rejected(&[command, REPORT_FILE], b"", "INVALID_SCENARIO");
    rejected(
        &[command, INPUT_FILE, "other.bsl"],
        b"",
        "USAGE: rentgen-expense --help",
    );
    assert_eq!(raw, cli(&[command, INPUT_FILE], b"", 0, ""));
}

#[test]
fn stock_register_accepts_only_scenarios_and_returns_the_unchanged_rule_result() {
    let cmd = "compare-stock-register";
    let baseline = cli(&[cmd, INPUT_FILE], b"", 0, "");
    assert_eq!(baseline, cli(&[cmd, "-"], INPUT, 0, ""));
    let stable = parse(&baseline);
    assert_eq!(stable["schema"], "rentgen.expense.stock-register/1");
    assert_eq!(stable["original"], stable["edited"]);
    assert_eq!(stable["reversal_changes"], json!([]));
    let mut variant = parse(INPUT);
    variant["commands"][5]["lines"][2]["milli"] = json!(47500);
    let raw = serde_json::to_vec(&variant).unwrap();
    let result = parse(&cli(&[cmd, "-"], &raw, 0, ""));
    assert_eq!(
        result["rule"],
        parse(&cli(&["compare-stock-rule", "-"], &raw, 0, ""))
    );
    assert_eq!(
        result["reversal_changes"],
        json!([{"step":10,"document":"RN-002","original":6,"edited":7}])
    );
    rejected(&[cmd, "-"], &baseline, "INVALID_SCENARIO");
    rejected(&[cmd, REPORT_FILE], b"", "INVALID_SCENARIO");
    rejected(
        &[cmd, INPUT_FILE, "-"],
        b"",
        "USAGE: rentgen-expense --help",
    );
    assert_eq!(baseline, cli(&[cmd, "-"], INPUT, 0, ""));
}

#[test]
fn compare_stock_step_matches_the_selected_trial_without_reusing_a_report() {
    let cmd = "compare-stock-step";
    let baseline = cli(&[cmd, INPUT_FILE, "6"], b"", 0, "");
    assert_eq!(baseline, cli(&[cmd, "-", "6"], INPUT, 0, ""));
    let mut input = parse(INPUT);
    input["commands"][5]["lines"][2]["milli"] = json!(47500);
    let raw = serde_json::to_vec(&input).unwrap();
    let step = parse(&cli(&[cmd, "-", "6"], &raw, 0, ""));
    let rule = parse(&cli(&["compare-stock-rule", "-"], &raw, 0, ""));
    assert_eq!(step["schema"], "rentgen.expense.stock-step/1");
    assert_eq!(step["scenario_sha256"], rule["scenario_sha256"]);
    for key in ["original", "edited"] {
        assert_eq!(step[key]["result"], rule["first"][key]);
        assert_eq!(
            step[key]["decision"],
            rule["first"][format!("{key}_decision")]
        );
    }
    for index in ["0", "06", "-1", " 6", "6.0", "11", "65"] {
        rejected(&[cmd, INPUT_FILE, index], b"", "INVALID_STEP");
    }
    rejected(&[cmd, "-", "6"], &baseline, "INVALID_SCENARIO");
    rejected(
        &[cmd, INPUT_FILE, "6", "extra"],
        b"",
        "USAGE: rentgen-expense --help",
    );
    assert_eq!(baseline, cli(&[cmd, INPUT_FILE, "6"], b"", 0, ""));
}

#[test]
fn compare_stock_path_accepts_only_a_scenario_and_one_absolute_command_number() {
    let cmd = "compare-stock-path";
    let baseline = cli(&[cmd, INPUT_FILE, "6"], b"", 0, "");
    assert_eq!(baseline, cli(&[cmd, "-", "6"], INPUT, 0, ""));
    assert!(parse(&baseline)["split"].is_null());
    let mut value = parse(INPUT);
    value["commands"][5]["lines"][2]["milli"] = json!(47500);
    let raw = serde_json::to_vec(&value).unwrap();
    let path = parse(&cli(&[cmd, "-", "6"], &raw, 0, ""));
    assert_eq!(
        path["comparison"],
        parse(&cli(&["compare-stock-step", "-", "6"], &raw, 0, ""))
    );
    assert_eq!(
        path["split"],
        json!({"line":92,"visit":2,"original_next":101,"edited_next":93,"condition":{"kind":"stock"}})
    );
    for index in ["0", "06", "-1", " 6", "6.0", "11", "65"] {
        rejected(&[cmd, INPUT_FILE, index], b"", "INVALID_STEP");
    }
    rejected(&[cmd, "-", "6"], &baseline, "INVALID_SCENARIO");
    rejected(
        &[cmd, INPUT_FILE, "6", "extra"],
        b"",
        "USAGE: rentgen-expense --help",
    );
}

#[test]
fn cli_executes_the_client_source_and_exposes_only_the_embedded_fragment() {
    let bsl = cli(&["run-bsl", INPUT_FILE], b"", 0, "");
    assert_eq!(bsl, cli(&["run-bsl", "-"], INPUT, 0, ""));
    assert_eq!(bsl, cli(&["run", "-"], INPUT, 0, ""));
    let detail = parse(&cli(&["explain-bsl", "-"], INPUT, 0, ""));
    assert_eq!(detail["report"], parse(REPORT));
    assert_eq!(detail["matched"], true);
    assert!(detail["path"].is_null());
    assert_eq!(detail["decisions"].as_array().unwrap().len(), 10);
    let text = detail["source"]["text"].as_str().unwrap();
    assert!(text.contains("Функция ПрименитьКоманду"));
    assert!(!text.contains("РазобратьСценарий"));
    for action in ["run-bsl", "explain-bsl"] {
        rejected(&[action, "-"], REPORT, "INVALID_SCENARIO");
        rejected(&[action, "fixtures"], b"", "READ_FAILED");
    }
}

#[test]
fn debug_uses_the_selected_call_and_preserves_the_real_comparison_operands() {
    let bytes = cli(&["debug-bsl", INPUT_FILE, "6"], b"", 0, "");
    assert_eq!(bytes, cli(&["debug-bsl", "-", "6"], INPUT, 0, ""));
    assert!(bytes.len() <= rentgen_posting_core::bsl::MAX_DEBUG_BYTES);
    let data = parse(&bytes);
    let explain = parse(&cli(&["explain-bsl", "-"], INPUT, 0, ""));
    assert_eq!(data["source"], explain["source"]);
    assert_eq!(data["step"], 6);
    assert_eq!(data["decision"], explain["decisions"][5]);
    let events = data["events"].as_array().unwrap();
    let stop = events.last().unwrap();
    assert_eq!(stop["line"], 93);
    assert_eq!(
        stop["stack"],
        json!([{"function":"ПрименитьКоманду","line":93},
               {"function":"РассчитатьШаги","line":48}])
    );
    let vars = &stop["locals"];
    assert_eq!(vars["Пара.Ключ"], "CABLE");
    assert_eq!(vars["Пара.Значение"], 110_000);
    assert_eq!(vars["Остатки[Пара.Ключ]"], 107_500);
    assert_eq!(vars["Движения.Количество()"], 0);
    assert_eq!(events.iter().filter(|e| e["line"] == 89).count(), 3);
    for index in [
        "", "0", "11", "65", "06", "-1", "+6", "6.0", " 6", "1e0", "262",
    ] {
        rejected(&["debug-bsl", INPUT_FILE, index], b"", "INVALID_STEP");
    }
    rejected(&["debug-bsl", "-", "1"], REPORT, "INVALID_SCENARIO");
}

#[test]
fn register_uses_only_the_requested_interval_and_preserves_earlier_cancellation_links() {
    let read = |from, to| parse(&cli(&["register", "-", from, to], INPUT, 0, ""));
    let partial = read("6", "8");
    assert_eq!(
        partial,
        parse(&cli(&["register", INPUT_FILE, "6", "8"], b"", 0, ""))
    );
    assert_eq!(partial["posted"], 1);
    assert_eq!(partial["cancelled"], 1);
    assert_eq!(partial["rejected"], 0);
    assert_eq!(
        partial["balances"][0],
        json!({"sku":"CABLE","opening_milli":107500,"issued_milli":7500,
            "returned_milli":12500,"closing_milli":112500})
    );
    assert_eq!(partial["movements"][3]["step"], 8);
    assert_eq!(partial["movements"][3]["reverses_step"], 1);
    let full = read("0", "10");
    assert_eq!(full["rejected"], 5);
    assert_eq!(full["movements"].as_array().unwrap().len(), 12);
    let empty = read("6", "6");
    assert_eq!(empty["movements"], json!([]));
    assert_eq!(empty["balances"][0]["closing_milli"], 107_500);
    for (from, to) in [
        ("7", "6"),
        ("0", "11"),
        ("-1", "3"),
        ("00", "1"),
        ("1", "+2"),
        ("0", "266"),
    ] {
        rejected(&["register", INPUT_FILE, from, to], b"", "INVALID_RANGE");
    }
    rejected(&["register", "-", "0", "10"], REPORT, "INVALID_SCENARIO");
}

#[test]
fn files_and_stdin_reproduce_the_manual_report_and_compare_in_both_directions() {
    let output = cli(&["run", INPUT_FILE], b"", 0, "");
    assert_eq!(output, cli(&["run", "-"], INPUT, 0, ""));
    assert!(output.ends_with(b"\n"));
    assert_eq!(output.iter().filter(|&&b| b == b'\n').count(), 1);
    assert_eq!(parse(&output), parse(REPORT));
    assert_eq!(parse(&output)["scenario"], parse(INPUT));
    observed(&output, None);
    comparison(&["compare", INPUT_FILE, REPORT_FILE], b"", None);
    comparison(&["compare", "-", REPORT_FILE], INPUT, None);
    // Object field order and whitespace are not part of the comparison.
    observed(&serde_json::to_vec(&parse(REPORT)).unwrap(), None);
}

#[test]
fn equal_traces_do_not_hide_a_different_order_of_input_lines() {
    let mut input = parse(INPUT);
    input["commands"][0]["lines"]
        .as_array_mut()
        .unwrap()
        .swap(1, 2);
    let changed = serde_json::to_vec(&input).unwrap();
    let output = cli(&["run", "-"], &changed, 0, "");
    let report = parse(&output);
    assert_eq!(report["trace"], parse(REPORT)["trace"]);
    assert_eq!(report["scenario"], input);
    let path = Some("$.scenario.commands[0].lines[1].milli");
    observed(&output, path);
    comparison(&["compare", "-", REPORT_FILE], &changed, path);
}

#[test]
fn comparison_returns_only_the_first_zero_based_path() {
    let expected = parse(REPORT);
    for (pointer, replacement, path) in [
        (
            "/trace/steps/0/revision",
            json!(9),
            "$.trace.steps[0].revision",
        ),
        (
            "/trace/steps/3/posted",
            json!(true),
            "$.trace.steps[3].posted",
        ),
        (
            "/trace/steps/4/status",
            json!("OK"),
            "$.trace.steps[4].status",
        ),
        (
            "/trace/steps/5/status",
            json!("PRIVATE_REASON\nPRIVATE_DETAILS"),
            "$.trace.steps[5].status",
        ),
        (
            "/trace/steps/6/movements/1/delta_milli",
            json!(3000),
            "$.trace.steps[6].movements[1].delta_milli",
        ),
        (
            "/trace/steps/7/movements",
            json!([]),
            "$.trace.steps[7].movements",
        ),
        (
            "/trace/steps/9/balances/3/milli",
            json!(0),
            "$.trace.steps[9].balances[3].milli",
        ),
    ] {
        let mut report = expected.clone();
        *report.pointer_mut(pointer).unwrap() = replacement;
        observed(&serde_json::to_vec(&report).unwrap(), Some(path));
    }
    let mut report = expected;
    let steps = report["trace"]["steps"].as_array_mut().unwrap();
    steps.swap(1, 2);
    steps[9]["document"] = json!("PRIVATE_LATER_DIFFERENCE");
    observed(
        &serde_json::to_vec(&report).unwrap(),
        Some("$.trace.steps[1].status"),
    );
}

#[test]
fn movements_and_balances_are_ordered_even_when_the_rows_are_unchanged() {
    for (field, path) in [
        ("movements", "$.trace.steps[6].movements[1].delta_milli"),
        ("balances", "$.trace.steps[6].balances[1].milli"),
    ] {
        let mut report = parse(REPORT);
        report["trace"]["steps"][6][field]
            .as_array_mut()
            .unwrap()
            .swap(1, 2);
        observed(&serde_json::to_vec(&report).unwrap(), Some(path));
    }
}

fn rejected(args: &[&str], stdin: &[u8], error: &str) {
    assert!(cli(args, stdin, 2, &format!("{error}\n")).is_empty());
}

fn invalid_scenario(input: &[u8]) {
    assert_eq!(replay(input).unwrap_err(), "INVALID_SCENARIO");
    assert_eq!(compare(input, REPORT).unwrap_err(), "INVALID_SCENARIO");
    rejected(&["run", "-"], input, "INVALID_SCENARIO");
    rejected(&["compare", "-", REPORT_FILE], input, "INVALID_SCENARIO");
}

fn invalid_report(report: &[u8]) {
    assert_eq!(compare(INPUT, report).unwrap_err(), "INVALID_REPORT");
    rejected(&["compare", INPUT_FILE, "-"], report, "INVALID_REPORT");
}

#[test]
fn scenario_and_report_require_exact_object_shapes_and_integer_types() {
    let input = parse(INPUT);
    let report = parse(REPORT);
    let positional = json!([
        input["schema"],
        input["warehouse"],
        input["opening"],
        input["commands"]
    ]);
    invalid_scenario(&serde_json::to_vec(&positional).unwrap());
    let positional = json!([report["scenario"], report["trace"]]);
    invalid_report(&serde_json::to_vec(&positional).unwrap());

    for (pointer, value) in [
        ("/opening/0", json!(["CABLE", 120000])),
        ("/commands/0/lines/0/milli", json!(4000.0)),
        ("/commands/0/expected_revision", json!(false)),
        ("/commands/9/document", json!(null)),
    ] {
        let mut changed = input.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        invalid_scenario(&serde_json::to_vec(&changed).unwrap());
    }
    for (pointer, value) in [
        ("/trace/steps/0/movements/0", json!(["CABLE", -12500])),
        ("/trace/steps/1/posted", json!(1)),
        ("/trace/steps/2/revision", json!("1")),
        ("/trace/steps/3/balances/0/milli", json!(107500.0)),
    ] {
        let mut changed = report.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        invalid_report(&serde_json::to_vec(&changed).unwrap());
    }
}

#[test]
fn duplicate_unknown_and_trailing_data_never_reach_diagnostics() {
    let mut input = parse(INPUT);
    let mut report = parse(REPORT);
    // Keep the original last value so a permissive JSON map would accept it.
    let duplicate = input
        .to_string()
        .replacen("\"milli\":", "\"milli\":1,\"milli\":", 1);
    invalid_scenario(duplicate.as_bytes());
    let duplicate = report
        .to_string()
        .replacen("\"revision\":", "\"revision\":1,\"revision\":", 1);
    invalid_report(duplicate.as_bytes());
    input["commands"][9]["PRIVATE_KEY"] = json!("PRIVATE_VALUE");
    report["trace"]["steps"][9]["PRIVATE_KEY"] = json!("PRIVATE_VALUE");
    invalid_scenario(&serde_json::to_vec(&input).unwrap());
    invalid_report(&serde_json::to_vec(&report).unwrap());
    invalid_scenario(&[INPUT, b"PRIVATE_TRAILING_BYTES"].concat());
    invalid_report(&[REPORT, b"\xffPRIVATE_TRAILING_BYTES"].concat());
}

#[test]
fn size_limits_are_inclusive_even_for_insignificant_json_whitespace() {
    assert_eq!((MAX_SCENARIO, MAX_REPORT), (256 * 1024, 1024 * 1024));
    let mut input = INPUT.to_vec();
    input.resize(MAX_SCENARIO, b' ');
    assert_eq!(parse(&cli(&["run", "-"], &input, 0, "")), parse(REPORT));
    input.push(b' ');
    invalid_scenario(&input);
    let mut report = REPORT.to_vec();
    report.resize(MAX_REPORT, b' ');
    observed(&report, None);
    report.push(b' ');
    invalid_report(&report);
}

#[test]
fn invocation_errors_disclose_neither_arguments_nor_partial_json() {
    let usage = "USAGE: rentgen-expense --help";
    rejected(&["compare", "-", "-"], b"", usage);
    rejected(&["run", INPUT_FILE, "PRIVATE_ARGUMENT"], b"", usage);
    rejected(&["run", "fixtures"], b"", "READ_FAILED");
    rejected(
        &["compare", INPUT_FILE, "fixtures/PRIVATE_MISSING"],
        b"",
        "READ_FAILED",
    );
}
