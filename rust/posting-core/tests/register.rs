use rentgen_posting_core::{
    model::{self, Command, Line, Report, Scenario},
    register::query,
    MAX_REPORT, MAX_SCENARIO,
};
use serde_json::{json, Value};

const INPUT: &[u8] = include_bytes!("../fixtures/expense.json");
const MANUAL: &[u8] = include_bytes!("../fixtures/expected.json");

fn stock(report: &Report, position: usize) -> &[model::Balance] {
    if position == 0 {
        &report.scenario.opening
    } else {
        &report.trace.steps[position - 1].balances
    }
}

#[test]
fn all_66_intervals_match_the_handwritten_report() {
    let manual: Report = serde_json::from_slice(MANUAL).unwrap();
    assert_eq!(manual.trace.steps.len(), 10);
    for after in 0..=10 {
        for through in after..=10 {
            let interval = &manual.trace.steps[after..through];
            let mut movements = Vec::new();
            for (i, step) in interval.iter().enumerate() {
                let number = after + i + 1;
                let origin = match number {
                    8 => Some(1),
                    10 => Some(7),
                    _ => None,
                };
                for item in &step.movements {
                    movements.push(json!({
                        "step": number, "document": step.document, "revision": step.revision,
                        "op": step.op, "sku": item.sku, "delta_milli": item.delta_milli,
                        "reverses_step": origin,
                    }));
                }
            }
            let balances: Vec<_> = stock(&manual, after)
                .iter()
                .zip(stock(&manual, through))
                .map(|(start, end)| {
                    let mut issued = 0i64;
                    let mut returned = 0i64;
                    for movement in interval.iter().flat_map(|step| &step.movements) {
                        if movement.sku == start.sku {
                            issued -= movement.delta_milli.min(0);
                            returned += movement.delta_milli.max(0);
                        }
                    }
                    json!({"sku": start.sku, "opening_milli": start.milli, "issued_milli": issued,
                        "returned_milli": returned, "closing_milli": end.milli})
                })
                .collect();
            let selected = (after + 1)..=through;
            let posted = [1, 7, 9]
                .into_iter()
                .filter(|n| selected.contains(n))
                .count();
            let cancelled = [8, 10].into_iter().filter(|n| selected.contains(n)).count();
            let rejected = (2..=6).filter(|n| selected.contains(n)).count();
            let expected = json!({
                "schema": "rentgen.expense.register/1", "warehouse": "SKLAD-01",
                "after": after, "through": through, "opening_count": 4,
                "posted": posted, "cancelled": cancelled, "rejected": rejected,
                "balances": balances, "movements": movements,
            });
            let actual = serde_json::to_value(query(INPUT, after, through).unwrap()).unwrap();
            assert_eq!(actual, expected, "after {after}, through {through}");
        }
    }
}

#[test]
fn a_rejected_repost_cannot_redirect_a_later_cancellation() {
    let mut input: Scenario = serde_json::from_slice(INPUT).unwrap();
    let mut rejected = input.commands[0].clone();
    rejected.expected_revision = 3;
    input.commands.push(rejected);
    input.commands.push(Command {
        op: "cancel".into(),
        document: "RN-001".into(),
        expected_revision: 3,
        lines: vec![],
    });
    let raw = serde_json::to_vec(&input).unwrap();
    let report = query(&raw, 10, 12).unwrap();
    assert_eq!(
        (report.posted, report.cancelled, report.rejected),
        (0, 1, 1)
    );
    assert_eq!(report.movements.len(), 2);
    for item in &report.movements {
        assert_eq!(
            (item.step, item.revision, item.reverses_step),
            (12, 4, Some(9))
        );
    }
    assert_eq!(report.movements[0].delta_milli, 2500);
    assert_eq!(report.movements[1].delta_milli, 6000);
    for (item, opening) in report.balances.iter().zip(&input.opening) {
        assert_eq!(item.closing_milli, opening.milli);
    }
}

#[test]
fn invalid_ranges_and_untrusted_reports_never_become_input() {
    for (after, through) in [(1, 0), (0, 11), (11, 11), (usize::MAX, usize::MAX)] {
        assert_eq!(query(INPUT, after, through), Err("INVALID_RANGE"));
    }
    assert_eq!(query(MANUAL, 0, 10), Err("INVALID_SCENARIO"));
    let mut input: Value = serde_json::from_slice(INPUT).unwrap();
    input["commands"][9]["op"] = json!("unknown");
    assert_eq!(
        query(&serde_json::to_vec(&input).unwrap(), 0, 1),
        Err("INVALID_SCENARIO")
    );
    input["commands"] = json!([]);
    input["opening"][0]["milli"] = json!(0);
    let empty = query(&serde_json::to_vec(&input).unwrap(), 0, 0).unwrap();
    assert!(empty.movements.is_empty());
    assert_eq!(empty.balances[0].closing_milli, 0);
    assert_eq!(empty.balances[1].closing_milli, 40000);
}

#[test]
fn maximum_turnover_is_exact_and_every_reversal_links_to_its_own_post() {
    const MAX: i64 = 999_999_999_999;
    let opening: Vec<_> = (0..32)
        .map(|n| model::Balance {
            sku: format!("S{n:031}"),
            milli: MAX,
        })
        .collect();
    let lines: Vec<_> = opening
        .iter()
        .rev()
        .map(|item| Line {
            sku: item.sku.clone(),
            milli: MAX,
        })
        .collect();
    let commands = (0..64)
        .map(|expected_revision| {
            let post = expected_revision % 2 == 0;
            Command {
                op: if post { "post" } else { "cancel" }.into(),
                document: "D".repeat(32),
                expected_revision,
                lines: if post { lines.clone() } else { vec![] },
            }
        })
        .collect();
    let input = Scenario {
        schema: "rentgen.expense/1".into(),
        warehouse: "W".repeat(32),
        opening,
        commands,
    };
    let raw = serde_json::to_vec(&input).unwrap();
    assert!(raw.len() <= MAX_SCENARIO);
    let report = query(&raw, 0, 64).unwrap();
    assert!(serde_json::to_vec(&report).unwrap().len() <= MAX_REPORT);
    assert_eq!(
        (report.posted, report.cancelled, report.rejected),
        (32, 32, 0)
    );
    assert_eq!(report.balances.len(), 32);
    for balance in &report.balances {
        assert_eq!((balance.opening_milli, balance.closing_milli), (MAX, MAX));
        assert_eq!(
            (balance.issued_milli, balance.returned_milli),
            (32 * MAX, 32 * MAX)
        );
    }
    assert_eq!(report.movements.len(), 64 * 32);
    for (i, movement) in report.movements.iter().enumerate() {
        let step = i / 32 + 1;
        assert_eq!(movement.step, step);
        assert_eq!(movement.sku, input.opening[i % 32].sku);
        assert_eq!(movement.reverses_step, (step % 2 == 0).then_some(step - 1));
        assert_eq!(movement.delta_milli, if step % 2 == 0 { MAX } else { -MAX });
    }

    // Keep every posting and cancellation on both sides, at full code width.
    // The two books and their one shared rule comparison must fit one report.
    let mut both = input;
    for command in &mut both.commands {
        for line in &mut command.lines {
            line.milli -= 1;
        }
    }
    let pair = rentgen_posting_core::bsl::stock_rule::compare_register(
        &serde_json::to_vec(&both).unwrap(),
    )
    .unwrap();
    assert_eq!(pair.original, pair.edited);
    assert_eq!(pair.original.movements.len(), 64 * 32);
    assert!(pair.reversal_changes.is_empty());
    assert!(serde_json::to_vec(&pair).unwrap().len() <= MAX_REPORT);
}
