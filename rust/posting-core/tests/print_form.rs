use rentgen_posting_core::{
    application::attest,
    correct,
    model::{Command, Line, Scenario},
    print_form::issue,
    MAX_SCENARIO,
};
use serde_json::{json, to_vec, Value};

const INPUT: &[u8] = include_bytes!("../fixtures/expense.json");
const STEP_NINE: &str = concat!(
    r#"{"schema":"rentgen.expense.print-form/1","warehouse":"SKLAD-01","document":"RN-001","#,
    r#""revision":3,"issued_at":9,"verified_through":10,"#,
    r#""scenario_sha256":"db78c80254b57a84810c23f11b125a6d89d4ea2336988654f9ab73767c48ecbe","#,
    r#""lines":[{"sku":"SOCKET","milli":6000},{"sku":"CABLE","milli":2500}],"#,
    r#""totals":[{"sku":"CABLE","milli":2500},{"sku":"SOCKET","milli":6000}]}"#
);

fn prefix(through: usize) -> Scenario {
    let mut scenario: Scenario = serde_json::from_slice(INPUT).unwrap();
    scenario.commands.truncate(through);
    scenario
}

fn line(sku: &str, milli: i64) -> Line {
    Line {
        sku: sku.into(),
        milli,
    }
}

#[test]
fn only_the_active_revision_can_print_and_the_wire_order_is_fixed() {
    let form = issue(INPUT, 9).unwrap();
    assert_eq!(form.scenario_sha256, attest(INPUT).unwrap().scenario_sha256);
    assert_eq!(serde_json::to_string(&form).unwrap(), STEP_NINE);
    for step in [1, 7] {
        assert_eq!(issue(INPUT, step), Err("POSTING_REVERSED"));
    }
    for step in [2, 3, 4, 5, 6, 8, 10] {
        assert_eq!(issue(INPUT, step), Err("NOT_POSTED"));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn cli_prints_exactly_one_line_from_file_or_stdin_and_no_form_on_error() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let run = |source: &str, step: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rentgen-expense"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["print-form", source, step])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if source == "-" {
            child.stdin.take().unwrap().write_all(INPUT).unwrap();
        }
        child.wait_with_output().unwrap()
    };
    let file = "fixtures/expense.json";
    for source in [file, "-"] {
        let output = run(source, "9");
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());
        assert_eq!(output.stdout, format!("{STEP_NINE}\n").as_bytes());
    }
    for (step, code) in [
        ("01", "INVALID_STEP"),
        ("+1", "INVALID_STEP"),
        ("0", "INVALID_STEP"),
        ("65", "INVALID_STEP"),
        ("1", "POSTING_REVERSED"),
        ("6", "NOT_POSTED"),
    ] {
        let output = run(file, step);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, format!("{code}\n").as_bytes());
    }
}

#[test]
fn rejected_reposts_cannot_replace_the_source_lines_or_merge_other_documents() {
    let mut scenario = prefix(7);
    let bytes = to_vec(&scenario).unwrap();
    let first = issue(&bytes, 1).unwrap();
    assert_eq!((first.revision, first.verified_through), (1, 7));
    assert_eq!(
        first.lines,
        [
            line("SOCKET", 4000),
            line("CABLE", 7500),
            line("CABLE", 5000)
        ]
    );
    assert_eq!(first.totals, [line("CABLE", 12500), line("SOCKET", 4000)]);
    // Code order differs from both the opening order and the document order.
    assert_eq!(
        issue(&bytes, 7).unwrap().totals,
        [
            line("CABLE", 7500),
            line("DUCT", 15000),
            line("SWITCH", 3000)
        ]
    );

    let reordered: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        issue(&serde_json::to_vec_pretty(&reordered).unwrap(), 1).unwrap(),
        first
    );
    scenario.commands[0].lines.swap(1, 2);
    let changed = issue(&to_vec(&scenario).unwrap(), 1).unwrap();
    assert_eq!(changed.totals, first.totals);
    assert_ne!(changed.lines, first.lines);
    assert_ne!(changed.scenario_sha256, first.scenario_sha256);
}

#[test]
fn a_correction_only_releases_its_accepted_replacement_for_printing() {
    let original = to_vec(&prefix(6)).unwrap();
    let before = issue(&original, 1).unwrap();
    let correction = include_bytes!("../fixtures/correction.json");
    let updated = correct(&original, correction).unwrap();
    let snapshot = to_vec(&updated.scenario).unwrap();
    assert_eq!(issue(&snapshot, 1), Err("POSTING_REVERSED"));
    assert_eq!(issue(&snapshot, 7), Err("NOT_POSTED"));
    let after = issue(&snapshot, 8).unwrap();
    assert_eq!((after.revision, after.verified_through), (3, 8));
    assert_eq!(after.document, before.document);
    assert_eq!(after.lines, [line("CABLE", 115000), line("SOCKET", 4000)]);
    assert_ne!(after.scenario_sha256, before.scenario_sha256);
    assert_eq!(issue(correction, 1), Err("INVALID_SCENARIO"));
    assert_eq!(issue(&original, 1).unwrap(), before);
}

#[test]
fn last_step_and_maximum_stock_allow_exactly_32_lines() {
    const MAX: i64 = 999_999_999_999;
    let mut scenario = prefix(0);
    assert_eq!(issue(&to_vec(&scenario).unwrap(), 1), Err("INVALID_STEP"));
    let sku = "S".repeat(32);
    let document = "D".repeat(32);
    scenario.opening[0].sku = sku.clone();
    scenario.opening[0].milli = MAX;
    let cancel = Command {
        op: "cancel".into(),
        document: document.clone(),
        expected_revision: 0,
        lines: vec![],
    };
    scenario.commands = vec![cancel; 63];
    let mut lines = vec![line(&sku, 1); 31];
    lines.push(line(&sku, MAX - 31));
    scenario.commands.push(Command {
        op: "post".into(),
        document,
        expected_revision: 0,
        lines,
    });
    let mut bytes = to_vec(&scenario).unwrap();
    bytes.resize(MAX_SCENARIO, b' ');
    let form = issue(&bytes, 64).unwrap();
    assert_eq!(
        (form.issued_at, form.verified_through, form.revision),
        (64, 64, 1)
    );
    assert_eq!(form.lines.len(), 32);
    assert_eq!(form.totals, [line(&sku, MAX)]);
    for step in [0, 65, usize::MAX] {
        assert_eq!(issue(&bytes, step), Err("INVALID_STEP"));
    }
    bytes.push(b' ');
    assert_eq!(issue(&bytes, 64), Err("INVALID_SCENARIO"));
    scenario.commands[63].lines[0].milli += 1;
    assert_eq!(issue(&to_vec(&scenario).unwrap(), 64), Err("NOT_POSTED"));
    scenario.commands[63].lines.push(line(&sku, 1));
    assert_eq!(
        issue(&to_vec(&scenario).unwrap(), 64),
        Err("INVALID_SCENARIO")
    );
}

#[test]
fn forged_state_duplicate_quantities_and_invalid_later_commands_are_rejected() {
    let report = include_bytes!("../fixtures/expected.json");
    assert_eq!(issue(report, 9), Err("INVALID_SCENARIO"));
    let mut source: Value = serde_json::from_slice(INPUT).unwrap();
    let ambiguous = source
        .to_string()
        .replace(r#""milli":"#, r#""milli":1,"milli":"#);
    assert_eq!(issue(ambiguous.as_bytes(), 9), Err("INVALID_SCENARIO"));
    source["commands"][9]["op"] = json!("invalid");
    assert_eq!(issue(&to_vec(&source).unwrap(), 9), Err("INVALID_SCENARIO"));
}
