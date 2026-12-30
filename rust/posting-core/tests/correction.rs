//! Atomic replacement of the lines of a posted expense document.
#![cfg(not(target_arch = "wasm32"))]

use rentgen_posting_core::{
    application, bsl,
    correction::{calculate, parse, Correction},
    model::{Command, Line, Scenario},
    operation, register, replay, MAX_OPERATION,
};
use serde::Serialize;

const CHANGE: &str = r#"{"warehouse":"SKLAD-01","document":"RN-001","expected_revision":1,"lines":[{"sku":"CABLE","milli":115000}]}"#;

fn compact(value: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

fn posted() -> Scenario {
    let mut scenario = replay(include_bytes!("../fixtures/opening.json"))
        .unwrap()
        .scenario;
    let issue = operation(include_bytes!("../fixtures/issue.json")).unwrap();
    scenario.commands.push(issue.command);
    scenario
}

fn cancel() -> Command {
    operation(include_bytes!("../fixtures/cancel.json"))
        .unwrap()
        .command
}

#[test]
fn replacement_uses_restored_stock_and_is_reproducible_as_two_ordinary_commands() {
    let original = posted();
    let change = parse(CHANGE.as_bytes()).unwrap();
    let report = calculate(&original, &change).unwrap();
    let mut expected = original.clone();
    expected.commands.push(cancel());
    expected.commands.push(Command {
        op: "post".into(),
        document: "RN-001".into(),
        expected_revision: 2,
        lines: change.lines.clone(),
    });
    let input = compact(&expected);
    assert_eq!(report, replay(&input).unwrap());
    assert_eq!(report, bsl::inspect(&input).unwrap().report);
    assert_eq!(report, calculate(&original, &change).unwrap());
    assert_eq!(calculate(&report.scenario, &change), Err("STALE_REVISION"));

    let steps = &report.trace.steps;
    assert_eq!(steps[0].balances[0].milli, 107_500);
    assert_eq!(steps[1].balances, original.opening);
    assert_eq!(steps[1].revision, 2);
    assert!(!steps[1].posted);
    assert_eq!(steps[2].balances[0].milli, 5_000);
    assert_eq!(steps[2].balances[1], original.opening[1]);
    assert_eq!(steps[2].revision, 3);
    assert!(steps[2].posted);

    let full = register::query(&input, 0, 3).unwrap();
    assert_eq!((full.posted, full.cancelled, full.rejected), (2, 1, 0));
    let cable = &full.balances[0];
    assert_eq!(cable.sku, "CABLE");
    assert_eq!(cable.opening_milli, 120_000);
    assert_eq!(cable.issued_milli, 127_500);
    assert_eq!(cable.returned_milli, 12_500);
    assert_eq!(cable.closing_milli, 5_000);
    assert_eq!(full.movements[2].reverses_step, Some(1));

    let receipt = application::attest(&input).unwrap();
    assert_eq!(receipt.decisions.len(), 3);
    assert_eq!(application::verify(&input, &compact(&receipt)), Ok(()));
    assert_eq!(
        application::verify(&compact(&original), &compact(&receipt)),
        Err("RECEIPT_MISMATCH")
    );
}

#[test]
fn a_failed_pair_keeps_the_original_posting_and_ledger_rejection_priority() {
    let mut scenario = posted();
    let before = scenario.clone();
    let mut change = parse(CHANGE.as_bytes()).unwrap();
    change.lines[0].milli = 121_000;
    assert_eq!(calculate(&scenario, &change), Err("INSUFFICIENT_STOCK"));
    assert_eq!(scenario, before);
    change.lines.push(Line {
        sku: "FUSE".into(),
        milli: 1,
    });
    assert_eq!(calculate(&scenario, &change), Err("UNKNOWN_SKU"));
    for revision in [0, 2, 64] {
        change.expected_revision = revision;
        assert_eq!(calculate(&scenario, &change), Err("STALE_REVISION"));
    }
    assert_eq!(scenario, before);
    scenario.commands.push(cancel());
    change.expected_revision = 2;
    assert_eq!(calculate(&scenario, &change), Err("NOT_POSTED"));
    scenario.commands.clear();
    change.expected_revision = 0;
    assert_eq!(calculate(&scenario, &change), Err("NOT_POSTED"));
}

#[test]
fn replacement_preserves_other_documents_and_the_order_of_duplicate_lines() {
    let mut scenario = posted();
    let mut other = scenario.commands[0].clone();
    other.document = "RN-002".into();
    other.lines = vec![Line {
        sku: "CABLE".into(),
        milli: 6_000,
    }];
    scenario.commands.push(other);
    let mut change = parse(CHANGE.as_bytes()).unwrap();
    assert_eq!(calculate(&scenario, &change), Err("INSUFFICIENT_STOCK"));
    change.lines[0].milli = 100_000;
    change.lines.push(Line {
        sku: "CABLE".into(),
        milli: 14_000,
    });
    let report = calculate(&scenario, &change).unwrap();
    assert_eq!(report.scenario.commands[3].lines, change.lines);
    let last = &report.trace.steps[3];
    assert_eq!(last.movements.len(), 1);
    assert_eq!(last.movements[0].delta_milli, -114_000);
    assert_eq!(last.balances[0].milli, 0);
}

#[test]
fn two_positions_are_required_even_when_the_prefix_contains_rejections() {
    let mut scenario = posted();
    let repeated = scenario.commands[0].clone();
    scenario.commands.resize(62, repeated.clone());
    let mut change = parse(CHANGE.as_bytes()).unwrap();
    let report = calculate(&scenario, &change).unwrap();
    assert_eq!(report.trace.steps.len(), 64);
    assert!(report.trace.steps[1..62]
        .iter()
        .all(|step| step.status == "STALE_REVISION"));
    assert_eq!(report.trace.steps[63].revision, 3);
    for _ in 63..=64 {
        scenario.commands.push(repeated.clone());
        assert_eq!(calculate(&scenario, &change), Err("HISTORY_FULL"));
    }
    change.warehouse = "OTHER".into();
    assert_eq!(calculate(&scenario, &change), Err("WAREHOUSE_MISMATCH"));
    scenario.commands.push(repeated);
    assert_eq!(calculate(&scenario, &change), Err("INVALID_SCENARIO"));
}

#[test]
fn typed_and_serialized_changes_obey_the_same_post_limits() {
    let scenario = posted();
    let valid = parse(CHANGE.as_bytes()).unwrap();
    let invalid: &[fn(&mut Correction)] = &[
        |c| c.warehouse.clear(),
        |c| c.document = "bad".into(),
        |c| c.expected_revision = 65,
        |c| c.lines.clear(),
        |c| c.lines = vec![c.lines[0].clone(); 33],
        |c| c.lines[0].sku = "A".repeat(33),
        |c| c.lines[0].milli = 0,
        |c| c.lines[0].milli = 1_000_000_000_000,
    ];
    for mutate in invalid {
        let mut change = valid.clone();
        mutate(&mut change);
        assert_eq!(parse(&compact(&change)), Err("INVALID_CORRECTION"));
        assert_eq!(calculate(&scenario, &change), Err("INVALID_CORRECTION"));
    }
    let mut limit = valid;
    limit.expected_revision = 64;
    limit.lines[0].milli = 999_999_999_999;
    limit.lines = vec![limit.lines[0].clone(); 32];
    assert_eq!(parse(&compact(&limit)).unwrap(), limit);
}

#[test]
fn wire_rejects_extra_duplicate_and_positional_fields_and_enforces_the_byte_limit() {
    for (from, to) in [
        (
            r#""expected_revision":1"#,
            r#""op":"post","expected_revision":1"#,
        ),
        (
            r#""document":"RN-001""#,
            r#""document":"RN-001","document":"RN-001""#,
        ),
        (r#""milli":115000"#, r#""milli":115000,"milli":115000"#),
        (r#""milli":115000"#, r#""milli":115000,"extra":false"#),
        ("115000", "115000.0"),
        (r#"{"sku":"CABLE","milli":115000}"#, r#"["CABLE",115000]"#),
    ] {
        let changed = CHANGE.replace(from, to);
        assert_ne!(changed, CHANGE);
        assert_eq!(parse(changed.as_bytes()), Err("INVALID_CORRECTION"));
    }
    let positional = br#"["SKLAD-01","RN-001",1,[{"sku":"CABLE","milli":115000}]]"#;
    assert_eq!(parse(positional), Err("INVALID_CORRECTION"));
    let mut padded = CHANGE.as_bytes().to_vec();
    padded.resize(MAX_OPERATION, b' ');
    assert_eq!(parse(&padded), parse(CHANGE.as_bytes()));
    padded.push(b' ');
    assert_eq!(parse(&padded), Err("INVALID_CORRECTION"));
}
