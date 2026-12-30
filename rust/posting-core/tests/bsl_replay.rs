//! Execute the bundled BSL through the public inspection API and compare each
//! decision with both native replay and stock implied by the active documents.
#![cfg(not(target_arch = "wasm32"))]

use rentgen_posting_core::{
    bsl::inspect,
    model::{Balance, Command, Line, Movement, Scenario, Step},
    replay, MAX_REPORT, MAX_SCENARIO,
};
use std::collections::BTreeMap;

const MAX: i64 = 999_999_999_999;

fn scenario(opening: Vec<Balance>, commands: Vec<Command>) -> Scenario {
    Scenario {
        schema: "rentgen.expense/1".into(),
        warehouse: "W".repeat(32),
        opening,
        commands,
    }
}

fn command(document: &str, expected_revision: u32, lines: &[(&str, i64)]) -> Command {
    Command {
        op: if lines.is_empty() { "cancel" } else { "post" }.into(),
        document: document.into(),
        expected_revision,
        lines: lines
            .iter()
            .map(|&(sku, milli)| Line {
                sku: sku.into(),
                milli,
            })
            .collect(),
    }
}

fn check(input: &Scenario, statuses: &[&str]) -> Vec<Step> {
    let raw = serde_json::to_vec(input).unwrap();
    assert!(raw.len() <= MAX_SCENARIO);
    let inspected = inspect(&raw).unwrap();
    let native = replay(&raw).unwrap();
    let report = inspected.report;
    assert!(serde_json::to_vec(&report).unwrap().len() <= MAX_REPORT);
    assert!(report.scenario == *input && native.scenario == *input);
    assert_eq!(report.trace.schema, "rentgen.expense.trace/1");
    assert_eq!(report.trace.warehouse, input.warehouse);
    assert_eq!(report.trace.schema, native.trace.schema);
    assert_eq!(report.trace.warehouse, native.trace.warehouse);
    let steps = report.trace.steps;
    assert_eq!(steps.len(), input.commands.len());
    assert_eq!(steps.len(), native.trace.steps.len());
    assert_eq!(steps.len(), inspected.decisions.len());
    assert_eq!(steps.len(), statuses.len());

    let source: Vec<_> = inspected.source.text.lines().collect();
    assert!(inspected.source.first_line > 0);
    let mut active = BTreeMap::new();
    let mut revisions = BTreeMap::new();
    let mut previous = &input.opening;
    for (i, (cmd, step)) in input.commands.iter().zip(&steps).enumerate() {
        assert_eq!(step, &native.trace.steps[i], "command {i}");
        assert_eq!(step.document, cmd.document);
        assert_eq!(step.op, cmd.op);
        assert_eq!(step.status, statuses[i], "command {i}");
        let line = inspected.decisions[i]
            .checked_sub(inspected.source.first_line)
            .unwrap();
        assert_eq!(source[line].trim(), format!("Возврат \"{}\";", statuses[i]));

        let doc = cmd.document.as_str();
        let revision = revisions.entry(doc).or_insert(0u32);
        if step.status == "OK" {
            assert_eq!(cmd.expected_revision, *revision);
            *revision += 1;
            if cmd.op == "post" {
                assert!(active.insert(doc, cmd).is_none());
            } else {
                assert!(active.remove(doc).is_some());
            }
        }
        assert_eq!(step.revision, *revision);
        assert_eq!(step.posted, active.contains_key(doc));

        // Recompute stock from all still-posted input lines, independently of
        // the engines' incremental updates and previously emitted movements.
        let mut stock = input.opening.clone();
        for line in active.values().flat_map(|posted| &posted.lines) {
            let item = stock.iter_mut().find(|b| b.sku == line.sku).unwrap();
            item.milli -= line.milli;
            assert!(item.milli >= 0);
        }
        assert_eq!(step.balances, stock, "command {i}");
        let changes: Vec<_> = previous
            .iter()
            .zip(&stock)
            .filter(|(before, after)| before.milli != after.milli)
            .map(|(before, after)| Movement {
                sku: before.sku.clone(),
                delta_milli: after.milli - before.milli,
            })
            .collect();
        assert_eq!(step.movements, changes, "command {i}");
        previous = &step.balances;
    }
    steps
}

fn invalid(input: &Scenario) {
    let raw = serde_json::to_vec(input).unwrap();
    assert!(raw.len() <= MAX_SCENARIO);
    assert_eq!(replay(&raw).err(), Some("INVALID_SCENARIO"));
    assert_eq!(inspect(&raw).err(), Some("INVALID_SCENARIO"));
}

#[test]
fn mixed_histories_preserve_decisions_across_quantities_and_line_orders() {
    let statuses = [
        "STALE_REVISION",
        "NOT_POSTED",
        "OK",
        "STALE_REVISION",
        "ALREADY_POSTED",
        "UNKNOWN_SKU",
        "INSUFFICIENT_STOCK",
        "OK",
        "OK",
        "STALE_REVISION",
        "INSUFFICIENT_STOCK",
        "OK",
        "STALE_REVISION",
        "OK",
        "OK",
        "NOT_POSTED",
    ];
    for q in [1, 17, MAX / 3] {
        let opening = [("Z", 3 * q), ("A", 2 * q), ("B", 0)]
            .into_iter()
            .map(|(sku, milli)| Balance {
                sku: sku.into(),
                milli,
            })
            .collect();
        let mut input = scenario(
            opening,
            vec![
                command("D", 64, &[]),
                command("D", 0, &[]),
                command("D", 0, &[("Z", q), ("A", q), ("Z", q)]),
                command("D", 0, &[("UNKNOWN", 1)]),
                command("D", 1, &[("UNKNOWN", 1)]),
                command("E", 0, &[("A", 1), ("B", 1), ("UNKNOWN", 1)]),
                command("E", 0, &[("A", 1), ("Z", q), ("Z", 1)]),
                command("E", 0, &[("Z", q), ("A", q)]),
                command("D", 1, &[]),
                command("D", 1, &[]),
                command("D", 2, &[("A", 1), ("B", 1)]),
                command("D", 2, &[("Z", q)]),
                command("E", 0, &[]),
                command("E", 1, &[]),
                command("D", 3, &[]),
                command("D", 4, &[]),
            ],
        );
        for _ in 0..input.opening.len() {
            for _ in 0..2 {
                let steps = check(&input, &statuses);
                assert!(steps[7].balances.iter().all(|b| b.milli == 0));
                assert_eq!(steps.last().unwrap().balances, input.opening);
                for cmd in &mut input.commands {
                    cmd.lines.reverse();
                }
            }
            input.opening.rotate_left(1);
        }
    }
}

#[test]
fn all_64_documents_move_all_32_items_at_full_code_width() {
    let opening: Vec<_> = (0..32)
        .map(|i| Balance {
            sku: format!("S{i:031}"),
            milli: MAX,
        })
        .collect();
    let commands = (0..64)
        .map(|i| {
            let quantity = if i == 63 {
                MAX - 63 * (MAX / 64)
            } else {
                MAX / 64
            };
            let mut lines: Vec<_> = opening
                .iter()
                .rev()
                .map(|b| Line {
                    sku: b.sku.clone(),
                    milli: quantity,
                })
                .collect();
            lines.rotate_left(i % 32);
            Command {
                op: "post".into(),
                document: format!("D{i:031}"),
                expected_revision: 0,
                lines,
            }
        })
        .collect();
    let steps = check(&scenario(opening, commands), &["OK"; 64]);
    assert!(steps.iter().all(|step| step.movements.len() == 32));
    assert!(steps[63].balances.iter().all(|b| b.milli == 0));
}

#[test]
fn empty_trace_oversized_aggregate_and_last_document_revision() {
    let mut input = scenario(
        vec![Balance {
            sku: "A".into(),
            milli: MAX,
        }],
        vec![],
    );
    assert!(check(&input, &[]).is_empty());
    input.commands.push(command("D", 0, &[("A", MAX); 32]));
    assert!(check(&input, &["INSUFFICIENT_STOCK"])[0]
        .movements
        .is_empty());
    input.commands[0].lines.push(Line {
        sku: "A".into(),
        milli: 1,
    });
    invalid(&input);
    input.commands = (0..64)
        .map(|revision| {
            if revision % 2 == 0 {
                command("D", revision, &[("A", MAX)])
            } else {
                command("D", revision, &[])
            }
        })
        .collect();
    let steps = check(&input, &["OK"; 64]);
    assert_eq!(steps[63].revision, 64);
    assert_eq!(steps[63].balances, input.opening);
    input.commands.push(command("D", 64, &[("A", 1)]));
    invalid(&input);
}
