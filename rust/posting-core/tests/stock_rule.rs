//! Check the two BSL runs against a manual boundary case as well as a real trial export.
use rentgen_posting_core::{
    bsl::{
        embedded_module,
        stock_rule::{compare, compare_register, RegisterComparison, ReversalChange},
    },
    register, trial, MAX_SCENARIO,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const SAMPLE: &[u8] = include_bytes!("../fixtures/expense.json");
const PROPOSAL: &[u8] = include_bytes!("../fixtures/trial.json");

fn boundary(quantity: i64) -> Vec<u8> {
    serde_json::to_vec(&json!({
    "schema":"rentgen.expense/1","warehouse":"W",
    "opening":[{"sku":"A","milli":11},{"sku":"B","milli":10}],
    "commands":[{"op":"post","document":"N","expected_revision":0,"lines":[
    {"sku":"A","milli":1},{"sku":"B","milli":7},{"sku":"B","milli":quantity}]}]
    }))
    .unwrap()
}

#[test]
fn only_exact_depletion_changes_the_result_and_never_spends_the_other_sku() {
    for n in [2, 4] {
        let result = compare(&boundary(n)).unwrap();
        assert!(
            result.first.is_none()
                && result.status_changes.is_empty()
                && result.balance_changes.is_empty()
                && result.movement_changes.is_empty()
        );
    }
    let result = compare(&boundary(3)).unwrap();
    let first = result.first.unwrap();
    assert_eq!(
        (
            first.step,
            first.sku.as_str(),
            first.available_milli,
            first.requested_milli
        ),
        (1, "B", 10, 10)
    );
    assert_eq!(first.original.status, "OK");
    assert_eq!(first.edited.status, "INSUFFICIENT_STOCK");
    assert_eq!(first.original.movements.len(), 2);
    assert!(first.edited.movements.is_empty());
    assert_eq!(
        first
            .original
            .balances
            .iter()
            .map(|x| x.milli)
            .collect::<Vec<_>>(),
        [10, 0]
    );
    assert_eq!(
        first
            .edited
            .balances
            .iter()
            .map(|x| x.milli)
            .collect::<Vec<_>>(),
        [11, 10]
    );
}

#[test]
fn equality_is_not_a_difference_if_a_later_item_already_forces_refusal() {
    let mut scene: Value = serde_json::from_slice(&boundary(4)).unwrap();
    scene["commands"][0]["lines"][0]["milli"] = json!(11);
    let result = compare(&serde_json::to_vec(&scene).unwrap()).unwrap();
    assert!(result.first.is_none());
    assert_eq!(result.steps, 1);
    scene["commands"] = json!([]);
    assert_eq!(
        compare(&serde_json::to_vec(&scene).unwrap()).unwrap().steps,
        0
    );
}

#[test]
fn a_refused_command_does_not_mask_later_depletion_of_two_products() {
    let mut scene: Value = serde_json::from_slice(&boundary(4)).unwrap();
    scene["commands"][0]["lines"][0]["milli"] = json!(11);
    let mut next = scene["commands"][0].clone();
    next["lines"][2]["milli"] = json!(3);
    let commands = scene["commands"].as_array_mut().unwrap();
    commands.push(next);
    commands.push(json!({"op":"cancel","document":"N","expected_revision":1,"lines":[]}));
    let result = compare(&serde_json::to_vec(&scene).unwrap()).unwrap();
    // Step one fails in both versions for different reasons. At the next
    // guard both products qualify, but the edited return is reached on A.
    let first = result.first.unwrap();
    assert_eq!(
        (first.step, first.sku.as_str(), first.requested_milli),
        (2, "A", 11)
    );
    assert_eq!(first.original.movements.len(), 2);
    assert!(first.edited.movements.is_empty());
    assert_eq!(result.status_changes, [2, 3]);
    assert_eq!(result.movement_changes, [2, 3]);
    assert_eq!(result.balance_changes, [2]);
}

#[test]
fn trial_export_exposes_the_stock_rule_and_later_reversal_without_persisting_the_edit() {
    let baseline = compare(SAMPLE).unwrap();
    assert!(baseline.first.is_none());
    let trial = trial::preview(SAMPLE, PROPOSAL).unwrap();
    let raw = trial::verified_copy(SAMPLE, &serde_json::to_vec(&trial).unwrap()).unwrap();
    let result = compare(raw.as_bytes()).unwrap();
    assert_eq!(result.schema, "rentgen.expense.stock-rule/1");
    assert_eq!(result.source_sha256, trial.source_sha256);
    assert_eq!(result.scenario_sha256, trial.trial_sha256);
    let edited =
        embedded_module().replacen("Пара.Значение > Остатки", "Пара.Значение >= Остатки", 1);
    assert_ne!(edited, embedded_module());
    assert_eq!(
        result.edited_sha256,
        format!("{:x}", Sha256::digest(edited.as_bytes()))
    );
    assert_eq!(result.original.replace("> ", ">= "), result.edited);
    assert_eq!(result.line, 92);
    assert_eq!(result.steps, 10);
    assert_eq!(result.status_changes, [6, 7]);
    assert_eq!(result.movement_changes, [6, 7, 10]);
    assert_eq!(result.balance_changes, [6, 7, 8, 9]);
    let first = result.first.unwrap();
    assert_eq!(
        (
            first.step,
            first.sku.as_str(),
            first.requested_milli,
            first.available_milli
        ),
        (6, "CABLE", 107500, 107500)
    );
    assert_eq!((first.original_decision, first.edited_decision), (112, 93));
    assert_eq!(first.original.document, "RN-002");
    assert_eq!((first.original.revision, first.edited.revision), (1, 0));
    assert_eq!(first.original.movements, trial.steps[0].after.movements);
    assert!(first.edited.movements.is_empty());
    assert_eq!(
        serde_json::to_vec(&compare(SAMPLE).unwrap()).unwrap(),
        serde_json::to_vec(&baseline).unwrap()
    );
}

#[test]
fn substitution_of_source_or_receipts_is_not_a_scenario() {
    let mut scene: Value = serde_json::from_slice(&boundary(3)).unwrap();
    scene["source"] = json!("other");
    for input in [
        serde_json::to_vec(&scene).unwrap(),
        vec![b' '; MAX_SCENARIO + 1],
        serde_json::to_vec(&compare(SAMPLE).unwrap()).unwrap(),
    ] {
        assert_eq!(compare(&input).unwrap_err(), "INVALID_SCENARIO");
        assert_eq!(compare_register(&input).unwrap_err(), "INVALID_SCENARIO");
    }
}

fn registers(commands: Value) -> RegisterComparison {
    let input = serde_json::to_vec(&json!({
        "schema":"rentgen.expense/1", "warehouse":"W",
        "opening":[{"sku":"A","milli":10}], "commands":commands,
    }))
    .unwrap();
    compare_register(&input).unwrap()
}

fn issue(document: &str, milli: i64) -> Value {
    json!({"op":"post","document":document,"expected_revision":0,"lines":[{"sku":"A","milli":milli}]})
}

fn cancel(document: &str) -> Value {
    json!({"op":"cancel","document":document,"expected_revision":1,"lines":[]})
}

#[test]
fn an_identical_return_can_reverse_different_postings() {
    // Z holds two units. N takes the last eight only in the original.
    // Once Z is cancelled the copy issues the same eight from a different step.
    let pair = registers(json!([
        issue("Z", 2),
        issue("N", 8),
        cancel("Z"),
        issue("N", 8),
        cancel("N")
    ]));
    assert_eq!(pair.rule.movement_changes, [2, 4]);
    assert_eq!(pair.rule.status_changes, [2, 4]);
    assert_eq!(pair.rule.balance_changes, [2, 3]);
    assert_eq!(pair.original.balances, pair.edited.balances);
    assert_eq!(
        pair.reversal_changes,
        [ReversalChange {
            step: 5,
            document: "N".into(),
            original: Some(2),
            edited: Some(4)
        }]
    );
    for book in [&pair.original, &pair.edited] {
        let last = book.movements.last().unwrap();
        assert_eq!((last.step, last.delta_milli), (5, 8));
        assert_eq!((book.posted, book.cancelled, book.rejected), (2, 2, 1));
    }
}

#[test]
fn refusal_on_either_side_carries_no_invented_reversal() {
    let pair = registers(json!([
        issue("N", 10),
        issue("P", 5),
        cancel("P"),
        cancel("N")
    ]));
    assert_eq!(
        serde_json::to_value(&pair.reversal_changes).unwrap(),
        json!([
            {"document":"P","step":3,"original":null,"edited":2},
            {"document":"N","step":4,"original":1,"edited":null}
        ])
    );
    assert_eq!(pair.original.movements.len(), 2);
    assert_eq!(pair.edited.movements.len(), 2);
    assert_eq!(pair.original.balances[0].closing_milli, 10);
    assert_eq!(pair.edited.balances[0].closing_milli, 10);
}

#[test]
fn register_comparison_preserves_the_rule_and_matches_independent_books() {
    let trial = trial::preview(SAMPLE, PROPOSAL).unwrap();
    let raw = trial::verified_copy(SAMPLE, &serde_json::to_vec(&trial).unwrap()).unwrap();
    let result = compare_register(raw.as_bytes()).unwrap();
    assert_eq!(result.schema, "rentgen.expense.stock-register/1");
    assert_eq!(
        serde_json::to_vec(&result.rule).unwrap(),
        serde_json::to_vec(&compare(raw.as_bytes()).unwrap()).unwrap()
    );
    assert_eq!(
        result.original,
        register::query(raw.as_bytes(), 0, 10).unwrap()
    );
    // In this fixture the >= refusal reproduces the pre-trial ledger exactly.
    assert_eq!(result.edited, register::query(SAMPLE, 0, 10).unwrap());
    assert_eq!(
        result.reversal_changes,
        [ReversalChange {
            step: 10,
            document: "RN-002".into(),
            original: Some(6),
            edited: Some(7)
        }]
    );
    let returned = |book: &register::Register| {
        book.movements
            .iter()
            .filter(|row| row.step == 10)
            .map(|row| (row.sku.clone(), row.delta_milli, row.reverses_step))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        returned(&result.original),
        [
            ("CABLE".to_owned(), 107500, Some(6)),
            ("SWITCH".to_owned(), 2000, Some(6))
        ]
    );
    assert_eq!(
        returned(&result.edited),
        [
            ("CABLE".to_owned(), 7500, Some(7)),
            ("SWITCH".to_owned(), 3000, Some(7)),
            ("DUCT".to_owned(), 15000, Some(7))
        ]
    );
    for (a, b) in result.original.balances.iter().zip(&result.edited.balances) {
        assert_eq!((&a.sku, a.closing_milli), (&b.sku, b.closing_milli));
    }
    assert_ne!(result.original.balances, result.edited.balances);
    let same = compare_register(SAMPLE).unwrap();
    assert_eq!(same.original, same.edited);
    assert!(same.reversal_changes.is_empty());
    let empty = registers(json!([]));
    assert_eq!(empty.original, empty.edited);
    assert!(empty.reversal_changes.is_empty() && empty.original.movements.is_empty());
}
