use crate::model::{Balance, Command, Movement, Scenario, Step, Trace};
use std::collections::BTreeMap;

pub(crate) const SCENARIO_SCHEMA: &str = "rentgen.expense/1";
pub(crate) const TRACE_SCHEMA: &str = "rentgen.expense.trace/1";
pub(crate) const CODE_ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-";
pub(crate) const MIN_CODE_LEN: usize = 1;
pub(crate) const MAX_CODE_LEN: usize = 32;
pub(crate) const MIN_OPENING_MILLI: i64 = 0;
pub(crate) const MIN_LINE_MILLI: i64 = 1;
pub(crate) const MAX_MILLI: i64 = 999_999_999_999;
pub(crate) const MIN_ITEMS: usize = 1;
pub(crate) const MAX_ITEMS: usize = 32;
pub(crate) const MAX_COMMANDS: usize = 64;
pub(crate) const POST: &str = "post";
pub(crate) const CANCEL: &str = "cancel";
const INVALID: &str = "INVALID_SCENARIO";

type Positions<'a> = BTreeMap<&'a str, usize>;

/// True if an application code or journal request ID fits the shared grammar.
pub fn valid_code(code: &str) -> bool {
    (MIN_CODE_LEN..=MAX_CODE_LEN).contains(&code.len())
        && code.bytes().all(|b| CODE_ALPHABET.as_bytes().contains(&b))
}

/// Bounds for a one-based line number and a replacement quantity.
pub fn valid_quantity_change(line: usize, new_milli: i64) -> bool {
    (MIN_ITEMS..=MAX_ITEMS).contains(&line) && (MIN_LINE_MILLI..=MAX_MILLI).contains(&new_milli)
}

pub(crate) fn validate(scenario: &Scenario) -> Result<Positions<'_>, &'static str> {
    if scenario.schema != SCENARIO_SCHEMA
        || !valid_code(&scenario.warehouse)
        || !(MIN_ITEMS..=MAX_ITEMS).contains(&scenario.opening.len())
        || scenario.commands.len() > MAX_COMMANDS
    {
        return Err(INVALID);
    }
    let mut positions = Positions::new();
    for (i, item) in scenario.opening.iter().enumerate() {
        if !valid_code(&item.sku)
            || !(MIN_OPENING_MILLI..=MAX_MILLI).contains(&item.milli)
            || positions.insert(item.sku.as_str(), i).is_some()
        {
            return Err(INVALID);
        }
    }
    for cmd in &scenario.commands {
        validate_command(cmd)?;
    }
    Ok(positions)
}

pub(crate) fn validate_command(cmd: &Command) -> Result<(), &'static str> {
    if !valid_code(&cmd.document) || cmd.expected_revision > MAX_COMMANDS as u32 {
        return Err(INVALID);
    }
    match cmd.op.as_str() {
        POST if (MIN_ITEMS..=MAX_ITEMS).contains(&cmd.lines.len()) => {
            for line in &cmd.lines {
                if !valid_code(&line.sku) || !(MIN_LINE_MILLI..=MAX_MILLI).contains(&line.milli) {
                    return Err(INVALID);
                }
            }
        }
        CANCEL if cmd.lines.is_empty() => {}
        _ => return Err(INVALID),
    }
    Ok(())
}

#[derive(Default)]
struct Document {
    revision: u32,
    // Positive quantities in opening order, retained only while posted.
    issued: Option<Vec<i64>>,
}

fn quantities(
    cmd: &Command,
    doc: &Document,
    balances: &[Balance],
    positions: &Positions<'_>,
) -> Result<Vec<i64>, &'static str> {
    if cmd.expected_revision != doc.revision {
        return Err("STALE_REVISION");
    }
    if cmd.op == CANCEL {
        return doc.issued.clone().ok_or("NOT_POSTED");
    }
    if doc.issued.is_some() {
        return Err("ALREADY_POSTED");
    }

    // At most 32 * MAX_MILLI per SKU, well within i64. Resolve all SKUs
    // before checking stock so a shortage never hides an unknown SKU.
    let mut totals = vec![0; balances.len()];
    for line in &cmd.lines {
        let &i = positions.get(line.sku.as_str()).ok_or("UNKNOWN_SKU")?;
        totals[i] += line.milli;
    }
    if totals.iter().zip(balances).any(|(&q, b)| q > b.milli) {
        return Err("INSUFFICIENT_STOCK");
    }
    Ok(totals)
}

/// Replay a complete scenario against its opening stock, without external state.
pub fn run(scenario: &Scenario) -> Result<Trace, &'static str> {
    let positions = validate(scenario)?;
    let mut balances = scenario.opening.clone();
    let mut documents = BTreeMap::<&str, Document>::new();
    let initial = Document::default();
    let mut steps = Vec::with_capacity(scenario.commands.len());
    for cmd in &scenario.commands {
        let key = cmd.document.as_str();
        let doc = documents.get(key).unwrap_or(&initial);
        let mut movements = Vec::new();
        let status = match quantities(cmd, doc, &balances, &positions) {
            Err(reason) => reason,
            Ok(totals) => {
                let posted = cmd.op == POST;
                for (item, &q) in balances.iter_mut().zip(&totals) {
                    if q == 0 {
                        continue;
                    }
                    let delta_milli = if posted { -q } else { q };
                    item.milli += delta_milli;
                    movements.push(Movement {
                        sku: item.sku.clone(),
                        delta_milli,
                    });
                }
                let next = Document {
                    revision: doc.revision + 1,
                    issued: posted.then_some(totals),
                };
                documents.insert(key, next);
                "OK"
            }
        };
        let after = documents.get(key).unwrap_or(&initial);
        steps.push(Step {
            document: cmd.document.clone(),
            op: cmd.op.clone(),
            revision: after.revision,
            posted: after.issued.is_some(),
            status: status.to_owned(),
            movements,
            balances: balances.clone(),
        });
    }
    Ok(Trace {
        schema: TRACE_SCHEMA.to_owned(),
        warehouse: scenario.warehouse.clone(),
        steps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Line;

    fn balance(sku: &str, milli: i64) -> Balance {
        Balance {
            sku: sku.into(),
            milli,
        }
    }

    fn scenario(commands: Vec<Command>) -> Scenario {
        Scenario {
            schema: "rentgen.expense/1".into(),
            warehouse: "W_1-2".into(),
            opening: vec![balance("Z", 10), balance("B", 0), balance("A", 7)],
            commands,
        }
    }

    fn post(document: &str, expected_revision: u32, lines: &[(&str, i64)]) -> Command {
        Command {
            op: "post".into(),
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

    fn cancel(document: &str, revision: u32) -> Command {
        Command {
            op: "cancel".into(),
            ..post(document, revision, &[])
        }
    }

    #[test]
    fn replay_preserves_other_documents_and_reverses_only_the_active_post() {
        let input = scenario(vec![
            post("D", 0, &[("A", 3), ("Z", 4), ("A", 2)]),
            post("E", 0, &[("Z", 6), ("A", 2)]),
            cancel("D", 1),
            post("D", 2, &[("A", 1)]),
            cancel("E", 1),
            cancel("D", 3),
        ]);
        let trace = run(&input).unwrap();
        assert_eq!(trace, run(&input).unwrap());
        assert_eq!(trace.schema, "rentgen.expense.trace/1");
        assert_eq!(trace.warehouse, input.warehouse);
        let expected = [
            (1, vec![("Z", -4), ("A", -5)]),
            (1, vec![("Z", -6), ("A", -2)]),
            (2, vec![("Z", 4), ("A", 5)]),
            (3, vec![("A", -1)]),
            (2, vec![("Z", 6), ("A", 2)]),
            (4, vec![("A", 1)]),
        ];
        let mut replay = input.opening.clone();
        assert_eq!(trace.steps.len(), expected.len());
        for (i, (revision, deltas)) in expected.into_iter().enumerate() {
            let step = &trace.steps[i];
            let cmd = &input.commands[i];
            assert_eq!(step.document, cmd.document);
            assert_eq!(step.op, cmd.op);
            assert_eq!(step.status, "OK");
            assert_eq!(step.posted, cmd.op == "post");
            assert_eq!(step.revision, revision);
            let actual: Vec<_> = step
                .movements
                .iter()
                .map(|m| (m.sku.as_str(), m.delta_milli))
                .collect();
            assert_eq!(actual, deltas);
            for (sku, delta) in deltas {
                let balance = replay.iter_mut().find(|b| b.sku == sku).unwrap();
                balance.milli += delta;
                assert!(balance.milli >= 0);
            }
            assert_eq!(step.balances, replay);
            let mut prefix = input.clone();
            prefix.commands.truncate(i + 1);
            assert_eq!(run(&prefix).unwrap().steps, trace.steps[..=i]);
        }
        assert_eq!(replay, input.opening);
    }

    #[test]
    fn rejection_priority_and_atomicity_hold_across_retries() {
        let input = scenario(vec![
            cancel("D", 64),
            cancel("D", 0),
            post("D", 0, &[("Z", 1), ("B", 1), ("MISSING", 1)]),
            post("D", 0, &[("Z", 1), ("A", 5), ("A", 3)]),
            post("D", 0, &[("Z", 10), ("A", 7)]),
            post("D", 0, &[("MISSING", 1)]),
            post("D", 1, &[("MISSING", 1)]),
            cancel("D", 0),
            post("E", 0, &[("A", 1)]),
            cancel("D", 1),
            cancel("D", 2),
        ]);
        let expected = [
            ("STALE_REVISION", 0, false),
            ("NOT_POSTED", 0, false),
            ("UNKNOWN_SKU", 0, false),
            ("INSUFFICIENT_STOCK", 0, false),
            ("OK", 1, true),
            ("STALE_REVISION", 1, true),
            ("ALREADY_POSTED", 1, true),
            ("STALE_REVISION", 1, true),
            ("INSUFFICIENT_STOCK", 0, false),
            ("OK", 2, false),
            ("NOT_POSTED", 2, false),
        ];
        let steps = run(&input).unwrap().steps;
        assert_eq!(steps.len(), expected.len());
        let mut previous = &input.opening;
        for (step, state) in steps.iter().zip(expected) {
            assert_eq!((step.status.as_str(), step.revision, step.posted), state);
            if step.status != "OK" {
                assert!(step.movements.is_empty());
                assert_eq!(&step.balances, previous);
            }
            previous = &step.balances;
        }
        assert!(steps[4].balances.iter().all(|b| b.milli == 0));
        assert_eq!(steps[9].balances, input.opening);
    }

    #[test]
    fn malformed_input_rejects_the_whole_scenario_including_a_valid_prefix() {
        let valid = scenario(vec![post("D", 0, &[("A", 1)]), cancel("D", 1)]);
        let invalid: &[fn(&mut Scenario)] = &[
            |s| s.schema = "rentgen.expense/2".into(),
            |s| s.warehouse.clear(),
            |s| s.warehouse = "W".repeat(33),
            |s| s.opening.clear(),
            |s| s.opening = (0..33).map(|i| balance(&i.to_string(), 0)).collect(),
            |s| s.opening.push(balance("A", 0)),
            |s| s.opening[0].sku = "Ä".into(),
            |s| s.opening[0].milli = -1,
            |s| s.opening[0].milli = MAX_MILLI + 1,
            |s| s.commands = vec![cancel("D", 0); 65],
            |s| s.commands[1].document = "d".into(),
            |s| s.commands[1].expected_revision = 65,
            |s| s.commands[1].op = "CANCEL".into(),
            |s| s.commands[1] = post("D", 0, &[]),
            |s| s.commands[1] = post("D", 0, &[("A", 1); 33]),
            |s| s.commands[1] = post("D", 0, &[("A ", 1)]),
            |s| s.commands[1] = post("D", 0, &[("A", 0)]),
            |s| s.commands[1] = post("D", 0, &[("A", -1)]),
            |s| s.commands[1] = post("D", 0, &[("A", MAX_MILLI + 1)]),
            |s| s.commands[0].op = "cancel".into(),
        ];
        for (i, mutate) in invalid.iter().enumerate() {
            let mut input = valid.clone();
            mutate(&mut input);
            assert_eq!(run(&input), Err("INVALID_SCENARIO"), "case {i}");
        }
    }

    #[test]
    fn limits_allow_empty_history_exact_depletion_and_full_reversal() {
        let mut input = scenario(Vec::new());
        input.warehouse = "W".repeat(32);
        input.opening = (0..32)
            .map(|i| balance(&i.to_string(), MAX_MILLI))
            .collect();
        assert!(run(&input).unwrap().steps.is_empty());
        input.commands.push(post("D", 0, &[("0", MAX_MILLI); 32]));
        assert_eq!(run(&input).unwrap().steps[0].status, "INSUFFICIENT_STOCK");
        input.commands = (0..64)
            .map(|i| {
                if i % 2 == 0 {
                    post("D", i, &[("0", MAX_MILLI)])
                } else {
                    cancel("D", i)
                }
            })
            .collect();
        let steps = run(&input).unwrap().steps;
        assert_eq!(steps.len(), 64);
        assert!(steps.iter().all(|step| step.status == "OK"));
        assert_eq!(steps[0].balances[0].milli, 0);
        assert_eq!(steps[63].revision, 64);
        assert_eq!(steps[63].balances, input.opening);
    }
}
