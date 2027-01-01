use rentgen_posting_core::{
    bsl::{
        debug,
        stock_rule::{compare_path, compare_step, Condition, PathComparison},
    },
    MAX_REPORT, MAX_SCENARIO,
};
use serde_json::{json, Value};

const LINKS: &[u8] = include_bytes!("../fixtures/stock-links.json");
const SAMPLE: &[u8] = include_bytes!("../fixtures/expense.json");

fn trial(raw: &[u8], step: usize, row: usize, milli: i64) -> Vec<u8> {
    let mut data: Value = serde_json::from_slice(raw).unwrap();
    data["commands"][step - 1]["lines"][row - 1]["milli"] = json!(milli);
    serde_json::to_vec(&data).unwrap()
}

fn transition(paths: &PathComparison) -> [usize; 4] {
    let d = paths.split.as_ref().unwrap();
    [d.line, d.visit, d.original_next, d.edited_next]
}

#[test]
fn each_path_reproduces_the_debugger_and_the_existing_step_contract() {
    for input in [
        SAMPLE.to_vec(),
        trial(SAMPLE, 6, 3, 47500),
        LINKS.to_vec(),
        trial(LINKS, 2, 1, 8000),
    ] {
        let n = serde_json::from_slice::<Value>(&input).unwrap()["commands"]
            .as_array()
            .unwrap()
            .len();
        for step in 1..=n {
            let p = compare_path(&input, step).unwrap();
            let debug = debug(&input, step).unwrap();
            assert_eq!(p.schema, "rentgen.expense.stock-path/1");
            assert_eq!(
                serde_json::to_vec(&p.comparison).unwrap(),
                serde_json::to_vec(&compare_step(&input, step).unwrap()).unwrap()
            );
            assert_eq!(
                p.original_lines,
                debug.events.iter().map(|e| e.line).collect::<Vec<_>>()
            );
            for (side, lines) in [
                (&p.comparison.original, &p.original_lines),
                (&p.comparison.edited, &p.edited_lines),
            ] {
                assert_eq!(lines.first(), Some(&67));
                assert_eq!(lines.last(), Some(&side.decision));
                assert_eq!(
                    lines.iter().filter(|&&line| line == 92).count(),
                    side.checks.len()
                );
            }
            assert_eq!(&p.original_lines[..p.common], &p.edited_lines[..p.common]);
            if let Some(t) = &p.split {
                assert_eq!(t.line, p.original_lines[p.common - 1]);
                assert_eq!(
                    t.visit,
                    p.original_lines[..p.common]
                        .iter()
                        .filter(|&&line| line == t.line)
                        .count()
                );
                assert_eq!(t.original_next, p.original_lines[p.common]);
                assert_eq!(t.edited_next, p.edited_lines[p.common]);
                assert_ne!(t.original_next, t.edited_next);
                assert!(!matches!(t.condition, Condition::Other));
            } else {
                assert_eq!(p.original_lines, p.edited_lines);
                assert_eq!(p.common, p.original_lines.len());
            }
            let bytes = serde_json::to_vec(&p).unwrap();
            assert!(bytes.len() <= MAX_REPORT);
            assert!(!std::str::from_utf8(&bytes).unwrap().contains("locals"));
        }
    }
}

#[test]
fn second_guard_then_revision_then_same_status_with_different_return_rows() {
    let raw = trial(SAMPLE, 6, 3, 47500);
    let stock = compare_path(&raw, 6).unwrap();
    assert_eq!(transition(&stock), [92, 2, 101, 93]);
    assert_eq!(stock.common, 24);
    assert_eq!(
        stock.edited_lines,
        [
            67, 71, 72, 74, 78, 80, 81, 82, 85, 86, 87, 89, 82, 85, 86, 87, 89, 82, 85, 86, 89, 91,
            92, 92, 93
        ]
    );
    assert!(matches!(stock.split.unwrap().condition, Condition::Stock));
    let revision = compare_path(&raw, 7).unwrap();
    assert_eq!(transition(&revision), [67, 1, 68, 71]);
    assert_eq!(revision.original_lines, [67, 68]);
    assert!(matches!(
        revision.split.unwrap().condition,
        Condition::Revision
    ));
    let cancel = compare_path(&raw, 10).unwrap();
    assert_eq!(transition(&cancel), [103, 4, 109, 104]);
    assert_eq!(cancel.comparison.original.decision, 112);
    assert_eq!(cancel.comparison.edited.decision, 112);
    assert_eq!(
        serde_json::to_value(cancel.split.unwrap().condition).unwrap(),
        json!({"kind":"movement","sku":"DUCT","original_milli":null,"edited_milli":15000})
    );
}

#[test]
fn same_sequence_does_not_imply_the_same_reversed_issue() {
    let raw = trial(LINKS, 2, 1, 8000);
    assert_eq!(
        transition(&compare_path(&raw, 2).unwrap()),
        [92, 1, 101, 93]
    );
    assert_eq!(transition(&compare_path(&raw, 4).unwrap()), [67, 1, 68, 71]);
    let p = compare_path(&raw, 5).unwrap();
    assert_eq!(p.original_lines, p.edited_lines);
    assert!(p.split.is_none());
    assert_eq!(p.comparison.original.result, p.comparison.edited.result);
    assert_eq!(p.comparison.original.reverses_step, Some(2));
    assert_eq!(p.comparison.edited.reverses_step, Some(4));
}

#[test]
fn the_next_visit_can_stay_on_the_same_line_and_end_with_the_same_refusal() {
    let mut data: Value = serde_json::from_slice(SAMPLE).unwrap();
    data["commands"][5]["lines"] = json!([
        {"sku":"CABLE","milli":107500},{"sku":"SWITCH","milli":25000}
    ]);
    let p = compare_path(&serde_json::to_vec(&data).unwrap(), 6).unwrap();
    assert_eq!(transition(&p), [92, 1, 92, 93]);
    assert_eq!(p.comparison.original.decision, 93);
    assert_eq!(p.comparison.edited.decision, 93);
    assert_eq!(p.comparison.original.checks[1].sku, "SWITCH");
    assert_eq!(p.comparison.edited.checks.len(), 1);
}

#[test]
fn a_path_cannot_be_replayed_as_a_scenario_or_select_a_missing_command() {
    for step in [0, 11, usize::MAX] {
        assert_eq!(compare_path(SAMPLE, step).unwrap_err(), "INVALID_STEP");
    }
    assert_eq!(
        compare_path(&vec![b' '; MAX_SCENARIO + 1], 1).unwrap_err(),
        "INVALID_SCENARIO"
    );
    let raw = serde_json::to_vec(&compare_path(SAMPLE, 6).unwrap()).unwrap();
    assert_eq!(compare_path(&raw, 6).unwrap_err(), "INVALID_SCENARIO");
    assert!(compare_path(SAMPLE, 6).unwrap().split.is_none());
}
