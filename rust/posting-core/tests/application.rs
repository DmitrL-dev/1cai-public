//! Contract for a reproducible replay of the built-in expense application.
#![cfg(not(target_arch = "wasm32"))]

use rentgen_posting_core::{
    application::{attest, describe, verify, Model, MAX_RECEIPT},
    bsl,
    model::{Command, Line, Report, Scenario},
    register, replay, MAX_SCENARIO,
};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const INPUT: &[u8] = include_bytes!("../fixtures/expense.json");
const EXPECTED: &[u8] = include_bytes!("../fixtures/expected.json");
const MODULE: &[u8] =
    include_bytes!("../../../integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl");

fn compact(value: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

fn digest(value: &impl Serialize) -> String {
    format!("{:x}", Sha256::digest(compact(value)))
}

#[test]
fn descriptor_identifies_one_document_and_the_exact_client_source() {
    let app = describe().unwrap();
    assert_eq!(app.schema, "rentgen.expense.application/1");
    assert!(MODULE.starts_with(&[0xef, 0xbb, 0xbf]));
    assert_eq!(app.source_sha256, format!("{:x}", Sha256::digest(MODULE)));
    assert_eq!(app.model_sha256, digest(&app.model));
    let model = app.model;
    assert_eq!(model.schema, "rentgen.expense.model/1");
    assert_eq!(model.scenario_schema, "rentgen.expense/1");
    assert_eq!(model.trace_schema, "rentgen.expense.trace/1");
    assert_eq!(model.document, "РасходнаяНакладная");
    assert_eq!(model.references[2].target, model.document);
    assert_eq!(model.references[3].field, "commands[].lines[].sku");
    assert_eq!(model.references[3].target, "opening[].sku");
    assert_eq!(model.register.schema, "rentgen.expense.register/1");
    assert_eq!(model.register.recorder, model.document);
    assert_eq!(model.types.quantity.kind, "i64");
    assert_eq!(model.types.quantity.milli_per_unit, 1000);
    assert_eq!(model.types.revision.max, 64);
    assert_eq!(model.limits.max_scenario_bytes, MAX_SCENARIO);
    assert_eq!(model.limits.max_opening, 32);
    assert_eq!(model.limits.max_commands, 64);
    assert_eq!(
        serde_json::to_value(&model.operations).unwrap(),
        json!([
            {"op":"post", "min_lines":1, "max_lines":32},
            {"op":"cancel", "min_lines":0, "max_lines":0}
        ])
    );
}

#[test]
fn manual_report_full_interval_and_every_decision_are_bound_without_raw_data() {
    let receipt = attest(INPUT).unwrap();
    let manual: Report = serde_json::from_slice(EXPECTED).unwrap();
    let bsl = bsl::inspect(INPUT).unwrap();
    let full = register::query(INPUT, 0, 10).unwrap();
    assert_eq!(receipt.schema, "rentgen.expense.replay-receipt/1");
    assert_eq!(receipt.application, describe().unwrap());
    assert_eq!(receipt.application.source_sha256, bsl.source.sha256);
    assert_eq!(receipt.scenario_sha256, digest(&manual.scenario));
    assert_eq!(receipt.report_sha256, digest(&manual));
    assert_eq!(receipt.register_sha256, digest(&full));
    assert_eq!(receipt.decisions, bsl.decisions);
    assert_eq!(receipt.decisions.len(), 10);
    assert_eq!(receipt.decisions[5], 93);
    let wire = serde_json::to_string(&receipt).unwrap();
    for value in ["SKLAD-01", "RN-001", "CABLE", "FUSE", "ПрименитьКоманду"] {
        assert!(!wire.contains(value));
    }
    assert_eq!(verify(INPUT, wire.as_bytes()), Ok(()));
}

#[test]
fn object_order_and_whitespace_do_not_matter_but_array_order_does() {
    let receipt = attest(INPUT).unwrap();
    let mut input: Value = serde_json::from_slice(INPUT).unwrap();
    let reordered = compact(&input);
    assert_ne!(reordered, compact(&replay(INPUT).unwrap().scenario));
    assert_eq!(attest(&reordered).unwrap(), receipt);
    let supplied = serde_json::to_vec_pretty(&serde_json::to_value(&receipt).unwrap()).unwrap();
    assert_eq!(verify(&reordered, &supplied), Ok(()));

    // Two rows of the same SKU contribute the same total in either order.
    input["commands"][0]["lines"]
        .as_array_mut()
        .unwrap()
        .swap(1, 2);
    let changed = compact(&input);
    assert_eq!(
        replay(&changed).unwrap().trace,
        replay(INPUT).unwrap().trace
    );
    assert_eq!(verify(&changed, &supplied), Err("RECEIPT_MISMATCH"));
}

#[test]
fn empty_history_and_last_revision_use_the_same_inclusive_upper_bound() {
    let mut scenario: Scenario = serde_json::from_slice(INPUT).unwrap();
    scenario.commands.clear();
    let input = compact(&scenario);
    let empty = attest(&input).unwrap();
    assert!(empty.decisions.is_empty());
    assert_eq!(
        empty.register_sha256,
        digest(&register::query(&input, 0, 0).unwrap())
    );
    assert_eq!(verify(&input, &compact(&empty)), Ok(()));

    let model = empty.application.model;
    let max = model.types.quantity.max_milli;
    assert_eq!(max, 999_999_999_999);
    scenario.warehouse = "W".repeat(model.types.code.max_length);
    scenario.opening[0].milli = max;
    let line = Line {
        sku: scenario.opening[0].sku.clone(),
        milli: max,
    };
    for revision in 0..model.types.revision.max {
        let post = revision % 2 == 0;
        scenario.commands.push(Command {
            op: if post { "post" } else { "cancel" }.into(),
            document: "D".into(),
            expected_revision: revision,
            lines: if post { vec![line.clone()] } else { vec![] },
        });
    }
    let input = compact(&scenario);
    let full = attest(&input).unwrap();
    assert_eq!(full.decisions.len(), 64);
    let stock = register::query(&input, 0, 64).unwrap();
    assert_eq!((stock.posted, stock.cancelled, stock.rejected), (32, 32, 0));
    assert_eq!(stock.movements[63].reverses_step, Some(63));
    assert_eq!(full.register_sha256, digest(&stock));
    assert_eq!(verify(&input, &compact(&full)), Ok(()));
    scenario.commands.push(scenario.commands[0].clone());
    assert_eq!(attest(&compact(&scenario)), Err("INVALID_SCENARIO"));
}

#[test]
fn invalid_types_codes_and_operations_reject_the_scenario_before_replay() {
    let receipt = compact(&attest(INPUT).unwrap());
    for (path, value) in [
        ("/schema", json!("rentgen.expense/2")),
        ("/commands/9/document", json!("not a code")),
        ("/commands/0/lines/0/sku", json!(5)),
        ("/commands/0/lines/0/milli", json!(1.0)),
        ("/commands/0/lines/0/milli", json!(0)),
        ("/commands/0/expected_revision", json!(65)),
        ("/opening/1/sku", json!("CABLE")),
        ("/opening/1/milli", json!(1_000_000_000_000_i64)),
        ("/commands/9/op", json!("PRIVATE_OPERATION")),
        ("/commands/9/op", json!("post")),
        ("/commands/0/op", json!("cancel")),
    ] {
        let mut input: Value = serde_json::from_slice(INPUT).unwrap();
        *input.pointer_mut(path).unwrap() = value;
        let bytes = compact(&input);
        assert_eq!(attest(&bytes), Err("INVALID_SCENARIO"), "{path}");
        assert_eq!(verify(&bytes, &receipt), Err("INVALID_SCENARIO"), "{path}");
    }
    // A well-formed reference to missing stock is a business rejection.
    assert_eq!(replay(INPUT).unwrap().trace.steps[4].status, "UNKNOWN_SKU");
}

#[test]
fn recomputing_a_foreign_models_hash_does_not_make_it_executable() {
    let original = attest(INPUT).unwrap();
    let changes: &[fn(&mut Model)] = &[
        |m| m.types.quantity.kind = "float".into(),
        |m| m.references[3].target = "commands[].document".into(),
        |m| m.operations[1].op = "delete".into(),
        |m| m.limits.max_commands += 1,
        |m| m.register.resource = "other".into(),
    ];
    for change in changes {
        let mut altered = original.clone();
        change(&mut altered.application.model);
        altered.application.model_sha256 = digest(&altered.application.model);
        assert_eq!(verify(INPUT, &compact(&altered)), Err("RECEIPT_MISMATCH"));
    }
}

#[test]
fn every_hash_version_and_decision_is_checked_against_the_local_run() {
    let receipt = serde_json::to_value(attest(INPUT).unwrap()).unwrap();
    let reject = |path: &str, value: Value, error| {
        let mut altered = receipt.clone();
        *altered.pointer_mut(path).unwrap() = value;
        assert_eq!(verify(INPUT, &compact(&altered)), Err(error), "{path}");
    };
    for path in [
        "/schema",
        "/application/schema",
        "/application/model/schema",
        "/application/model/scenario_schema",
        "/application/model/trace_schema",
        "/application/model/register/schema",
    ] {
        reject(path, json!("future/2"), "UNSUPPORTED_RECEIPT");
    }
    for path in [
        "/application/source_sha256",
        "/application/model_sha256",
        "/scenario_sha256",
        "/report_sha256",
        "/register_sha256",
    ] {
        reject(path, json!("0".repeat(64)), "RECEIPT_MISMATCH");
        reject(path, json!("A".repeat(64)), "INVALID_RECEIPT");
        reject(path, json!("f".repeat(63)), "INVALID_RECEIPT");
    }
    reject("/decisions/5", json!(94), "RECEIPT_MISMATCH");
    reject("/decisions", json!([]), "RECEIPT_MISMATCH");
    reject("/decisions/5", json!(0), "INVALID_RECEIPT");
    reject("/decisions", json!(vec![1; 65]), "INVALID_RECEIPT");
}

#[test]
fn receipt_parser_rejects_extra_duplicate_and_positional_fields_and_enforces_size() {
    let receipt = attest(INPUT).unwrap();
    let text = serde_json::to_string(&receipt).unwrap();
    for field in [
        r#""schema":"rentgen.expense.replay-receipt/1""#,
        r#""kind":"i64""#,
        r#""op":"post""#,
    ] {
        let duplicate = text.replacen(field, &format!("{field},{field}"), 1);
        assert_ne!(duplicate, text);
        assert_eq!(verify(INPUT, duplicate.as_bytes()), Err("INVALID_RECEIPT"));
    }
    let mut extra = serde_json::to_value(&receipt).unwrap();
    extra["application"]["model"]["operations"][1]["hidden"] = json!("PRIVATE_VALUE");
    assert_eq!(verify(INPUT, &compact(&extra)), Err("INVALID_RECEIPT"));
    extra["application"]["model"]["operations"][1] = json!(["cancel", 0, 0]);
    assert_eq!(verify(INPUT, &compact(&extra)), Err("INVALID_RECEIPT"));

    let mut wire = text.into_bytes();
    assert_eq!(MAX_RECEIPT, 64 * 1024);
    assert!(wire.len() < MAX_RECEIPT);
    wire.resize(MAX_RECEIPT, b' ');
    assert_eq!(verify(INPUT, &wire), Ok(()));
    wire.push(b' ');
    assert_eq!(verify(INPUT, &wire), Err("INVALID_RECEIPT"));
}
