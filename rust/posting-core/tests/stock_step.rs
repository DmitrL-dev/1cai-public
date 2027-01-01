use rentgen_posting_core::{
    bsl::{
        debug,
        stock_rule::{compare_register, compare_step},
    },
    replay, MAX_REPORT, MAX_SCENARIO,
};
use serde_json::{json, Value};

const LINKS: &[u8] = include_bytes!("../fixtures/stock-links.json");
const SAMPLE: &[u8] = include_bytes!("../fixtures/expense.json");

fn example() -> Vec<u8> {
    let mut case: Value = serde_json::from_slice(LINKS).unwrap();
    case["commands"][1]["lines"][0]["milli"] = json!(8_000);
    serde_json::to_vec(&case).unwrap()
}

#[test]
fn command_evidence_keeps_each_source_and_follows_the_executed_path() {
    let input = example();
    let pair = compare_register(&input).unwrap();
    let ledger = replay(&input).unwrap();
    for step in 1..=9 {
        let diff = compare_step(&input, step).unwrap();
        let recording = debug(&input, step).unwrap();
        assert_eq!(diff.schema, "rentgen.expense.stock-step/1");
        assert_eq!((diff.line, diff.step), (92, step));
        assert_eq!(diff.scenario_sha256, pair.rule.scenario_sha256);
        assert_eq!(diff.original.source_sha256, pair.rule.source_sha256);
        assert_eq!(diff.edited.source_sha256, pair.rule.edited_sha256);
        assert_eq!(diff.original.result, ledger.trace.steps[step - 1]);
        assert_eq!(diff.original.decision, recording.decision);
        assert_eq!(
            diff.original.checks.len(),
            recording
                .events
                .iter()
                .filter(|e| e.line == diff.line)
                .count()
        );
        for (execution, book) in [
            (&diff.original, &pair.original),
            (&diff.edited, &pair.edited),
        ] {
            let movements: Vec<_> = book.movements.iter().filter(|m| m.step == step).collect();
            assert_eq!(
                execution.reverses_step,
                movements.first().and_then(|m| m.reverses_step)
            );
            assert_eq!(execution.result.movements.len(), movements.len());
            for (m, r) in execution.result.movements.iter().zip(movements) {
                assert_eq!((&m.sku, m.delta_milli), (&r.sku, r.delta_milli));
            }
        }
        assert!(serde_json::to_vec(&diff).unwrap().len() <= MAX_REPORT);
    }
}

#[test]
fn equality_precedes_a_revision_conflict_then_two_equal_returns() {
    let input = example();
    let start = compare_step(&input, 2).unwrap();
    for run in [&start.original, &start.edited] {
        assert_eq!((run.revision_before, run.posted_before), (0, false));
        assert_eq!(
            serde_json::to_value(&run.checks).unwrap(),
            json!([
                {"sku":"CABLE","requested_milli":8000,"available_milli":8000}
            ])
        );
    }
    assert_eq!((start.original.decision, start.edited.decision), (112, 93));
    let next = compare_step(&input, 4).unwrap();
    assert_eq!(next.expected_revision, 0);
    let a = next.original;
    let b = next.edited;
    assert_eq!(
        (a.revision_before, a.posted_before, a.decision),
        (1, true, 68)
    );
    assert_eq!(a.result.status, "STALE_REVISION");
    assert!(a.checks.is_empty() && a.result.movements.is_empty());
    assert_eq!(
        (b.revision_before, b.posted_before, b.decision),
        (0, false, 112)
    );
    assert_eq!(b.result.status, "OK");
    assert_eq!(b.checks.len(), 1);
    assert_eq!(
        (b.checks[0].requested_milli, b.checks[0].available_milli),
        (8000, 10000)
    );
    let end = compare_step(&input, 5).unwrap();
    assert_eq!(end.expected_revision, 1);
    assert_eq!(end.original.result, end.edited.result);
    assert!(end.original.checks.is_empty() && end.edited.checks.is_empty());
    assert_eq!(
        (end.original.reverses_step, end.edited.reverses_step),
        (Some(2), Some(4))
    );
    for (step, origin) in [(8, 7), (9, 6)] {
        let pair = compare_step(&input, step).unwrap();
        let (ok, no) = if step == 8 {
            (pair.edited, pair.original)
        } else {
            (pair.original, pair.edited)
        };
        assert_eq!(ok.reverses_step, Some(origin));
        assert_eq!(no.reverses_step, None);
        assert_eq!(
            (no.decision, no.result.status.as_str()),
            (68, "STALE_REVISION")
        );
        assert!(no.checks.is_empty() && no.result.movements.is_empty());
    }
}

#[test]
fn the_guard_uses_aggregates_and_stops_on_the_first_failure() {
    let mut case: Value = serde_json::from_slice(SAMPLE).unwrap();
    case["commands"][5]["lines"] = json!([
        {"sku":"CABLE","milli":60000},{"sku":"CABLE","milli":47500},
        {"sku":"SWITCH","milli":25000}
    ]);
    let input = serde_json::to_vec(&case).unwrap();
    let step = compare_step(&input, 6).unwrap();
    assert_eq!(step.original.result, step.edited.result);
    assert_eq!(step.original.result.status, "INSUFFICIENT_STOCK");
    assert_eq!(
        serde_json::to_value(step.original.checks).unwrap(),
        json!([
            {"sku":"CABLE","requested_milli":107500,"available_milli":107500},
            {"sku":"SWITCH","requested_milli":25000,"available_milli":24000}
        ])
    );
    assert_eq!(
        serde_json::to_value(step.edited.checks).unwrap(),
        json!([
            {"sku":"CABLE","requested_milli":107500,"available_milli":107500}
        ])
    );
}

#[test]
fn only_checked_scenarios_and_in_range_commands_are_accepted() {
    for step in [0, 10, usize::MAX] {
        assert_eq!(compare_step(LINKS, step).unwrap_err(), "INVALID_STEP");
    }
    let raw = serde_json::to_vec(&compare_step(LINKS, 1).unwrap()).unwrap();
    assert_eq!(compare_step(&raw, 1).unwrap_err(), "INVALID_SCENARIO");
    assert_eq!(
        compare_step(&vec![b' '; MAX_SCENARIO + 1], 1).unwrap_err(),
        "INVALID_SCENARIO"
    );
    let untouched = compare_step(LINKS, 2).unwrap();
    assert_eq!(untouched.original.result, untouched.edited.result);
    assert_eq!(untouched.original.checks[0].requested_milli, 9000);
}
