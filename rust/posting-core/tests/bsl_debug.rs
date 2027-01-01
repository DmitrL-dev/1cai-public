//! The debugger observes the selected invocation of the bundled client code.
use rentgen_posting_core::bsl::{debug, inspect, DebugEvent, DebugReport, MAX_DEBUG_BYTES};
use rentgen_posting_core::{replay, MAX_SCENARIO};
use serde_json::{json, Value};

const INPUT: &[u8] = include_bytes!("../fixtures/expense.json");
const MAX: i64 = 999_999_999_999;

fn at(trace: &DebugReport, line: usize) -> Vec<&DebugEvent> {
    trace.events.iter().filter(|e| e.line == line).collect()
}

fn bounded(trace: &DebugReport) {
    assert!(!trace.events.is_empty() && trace.events.len() <= 768);
    assert!(serde_json::to_vec(trace).unwrap().len() < MAX_DEBUG_BYTES);
    assert_eq!(trace.events.first().unwrap().line, 67);
    assert_eq!(trace.events.last().unwrap().line, trace.decision);
    for event in &trace.events {
        assert_eq!(event.stack[0].function, "ПрименитьКоманду");
        assert_eq!(event.stack[0].line, event.line);
        assert_eq!(event.stack[1].function, "РассчитатьШаги");
        assert_eq!(event.stack[1].line, 48);
        assert!(event.locals.len() <= 32);
        for value in event.locals.values() {
            assert!(value.is_null() || value.is_i64() || value.is_boolean() || value.is_string());
        }
    }
}

#[test]
fn events_match_the_actual_returns_of_all_commands_without_changing_replay() {
    let original = inspect(INPUT).unwrap();
    let before = serde_json::to_vec(&original).unwrap();
    for (i, cmd) in original.report.scenario.commands.iter().enumerate() {
        let trace = debug(INPUT, i + 1).unwrap();
        bounded(&trace);
        assert_eq!(trace.step, i + 1);
        assert_eq!(trace.decision, original.decisions[i]);
        assert_eq!(trace.source.sha256, original.source.sha256);
        assert_eq!(trace.source.first_line, original.source.first_line);
        assert_eq!(trace.source.text, original.source.text);
        for event in &trace.events {
            assert_eq!(event.locals["Действие.document"], cmd.document);
            assert_eq!(event.locals["Действие.op"], cmd.op);
        }
    }
    assert_eq!(
        before,
        serde_json::to_vec(&inspect(INPUT).unwrap()).unwrap()
    );
    assert_eq!(original.report, replay(INPUT).unwrap());
    assert!(original.explain().unwrap().comparison.matched);
}

#[test]
fn refusal_keeps_both_loop_passes_and_the_values_before_each_insert() {
    let trace = debug(INPUT, 6).unwrap();
    let inserts = at(&trace, 89);
    assert_eq!(inserts.len(), 3);
    for (event, (sku, quantity, sum)) in inserts.iter().zip([
        ("SWITCH", 2_000, 0),
        ("CABLE", 60_000, 0),
        ("CABLE", 50_000, 60_000),
    ]) {
        assert_eq!(event.locals["Позиция.sku"], sku);
        assert_eq!(event.locals["Позиция.milli"], quantity);
        assert_eq!(event.locals["Сумма"], sum);
    }
    let checks = at(&trace, 92);
    assert_eq!(checks.len(), 2);
    assert_eq!(checks[0].locals["Пара.Ключ"], "SWITCH");
    assert_eq!(checks[1].locals["Пара.Ключ"], "CABLE");
    let last = trace.events.last().unwrap();
    assert_eq!(last.line, 93);
    assert_eq!(last.locals["Пара.Ключ"], "CABLE");
    assert_eq!(last.locals["Пара.Значение"], 110_000);
    assert_eq!(last.locals["Остатки[Пара.Ключ]"], 107_500);
    assert_eq!(last.locals["Движения.Количество()"], 0);
    assert!(!last.locals.contains_key("Дельта"));
    let encoded = serde_json::to_value(&trace).unwrap();
    assert_eq!(encoded.as_object().unwrap().len(), 4);
    assert_eq!(encoded["step"], 6);
    assert_eq!(encoded["decision"], 93);
    assert_eq!(encoded["source"]["first_line"], trace.source.first_line);
    assert_eq!(
        encoded["events"].as_array().unwrap().last().unwrap(),
        &json!({
            "line":93, "stack":[
                {"function":"ПрименитьКоманду","line":93},
                {"function":"РассчитатьШаги","line":48}
            ], "locals":last.locals
        })
    );
}

#[test]
fn early_returns_only_show_reached_conditions_and_initialized_variables() {
    for (step, lines) in [
        (2, vec![67, 68]),
        (3, vec![67, 71, 72, 73]),
        (4, vec![67, 71, 72, 74, 75]),
    ] {
        let trace = debug(INPUT, step).unwrap();
        assert_eq!(
            trace.events.iter().map(|e| e.line).collect::<Vec<_>>(),
            lines
        );
        assert!(!trace.events[0].locals.contains_key("Проведение"));
    }
    let unknown = debug(INPUT, 5).unwrap();
    let end = unknown.events.last().unwrap();
    assert_eq!(end.line, 83);
    assert_eq!(end.locals["Позиция.sku"], "FUSE");
    assert!(end.locals["Остатки[Позиция.sku]"].is_null());
    assert!(!end.locals.contains_key("Пара.Ключ"));
}

#[test]
fn two_successes_share_a_return_line_but_capture_different_mutations() {
    let post = debug(INPUT, 1).unwrap();
    let cancel = debug(INPUT, 8).unwrap();
    assert_eq!(post.decision, cancel.decision);
    assert_eq!(at(&post, 105)[0].locals["Дельта"], -12_500);
    assert_eq!(at(&cancel, 105)[0].locals["Дельта"], 12_500);
    assert_eq!(at(&cancel, 105)[0].locals["Остатки[Позиция.sku]"], 100_000);
    assert_eq!(at(&cancel, 106)[0].locals["Остатки[Позиция.sku]"], 112_500);
    assert_eq!(at(&cancel, 106)[0].locals["Движения.Количество()"], 0);
    assert_eq!(at(&cancel, 109)[0].locals["Состояние.Ревизия"], 1);
    assert_eq!(at(&cancel, 110)[0].locals["Состояние.Ревизия"], 2);
    let end = cancel.events.last().unwrap();
    assert_eq!(end.locals["Состояние.Проведен"], false);
    assert!(end.locals["Состояние.Списание"].is_null());
    assert_eq!(end.locals["Движения.Количество()"], 2);
}

#[test]
fn full_history_keeps_the_last_movement_and_return_within_the_wire_limit() {
    let opening: Vec<_> = (0..32)
        .map(|i| json!({"sku":format!("S{i:031}"),"milli":MAX}))
        .collect();
    let last = MAX - 63 * (MAX / 64);
    let commands: Vec<_> = (0..64)
        .map(|i| {
            let quantity = if i == 63 { last } else { MAX / 64 };
            let lines: Vec<_> = opening
                .iter()
                .rev()
                .map(|item| json!({"sku":item["sku"],"milli":quantity}))
                .collect();
            json!({"document":format!("D{i:031}"),"op":"post","expected_revision":0,"lines":lines})
        })
        .collect();
    let input = serde_json::to_vec(&json!({
        "schema":"rentgen.expense/1","warehouse":"W".repeat(32),"opening":opening,"commands":commands
    })).unwrap();
    assert!(input.len() <= MAX_SCENARIO);
    let trace = debug(&input, 64).unwrap();
    bounded(&trace);
    assert_eq!(trace.decision, 112);
    for line in [89, 92, 105, 106] {
        assert_eq!(at(&trace, line).len(), 32);
    }
    let final_update = &at(&trace, 105)[31].locals;
    assert_eq!(final_update["Позиция.sku"], format!("S{:031}", 31));
    assert_eq!(final_update["Остатки[Позиция.sku]"], last);
    assert_eq!(final_update["Дельта"], -last);
    let end = trace.events.last().unwrap();
    assert_eq!(end.locals["Остатки[Позиция.sku]"], 0);
    assert_eq!(end.locals["Движения.Количество()"], 32);
    assert_eq!(end.locals["Состояние.Ревизия"], 1);
}

#[test]
fn invalid_indices_and_scenarios_never_return_partial_events() {
    for step in [0, 11, usize::MAX] {
        assert_eq!(debug(INPUT, step).unwrap_err(), "INVALID_STEP");
    }
    let mut empty: Value = serde_json::from_slice(INPUT).unwrap();
    empty["commands"] = json!([]);
    assert_eq!(
        debug(&serde_json::to_vec(&empty).unwrap(), 1).unwrap_err(),
        "INVALID_STEP"
    );
    empty["opening"] = json!([]);
    assert_eq!(
        debug(&serde_json::to_vec(&empty).unwrap(), 1).unwrap_err(),
        "INVALID_SCENARIO"
    );
    assert_eq!(debug(b"{}", 1).unwrap_err(), "INVALID_SCENARIO");
}

#[test]
fn conditional_visits_use_real_values_and_one_based_ordinals() {
    use rentgen_posting_core::bsl::condition::matching_visits;
    let trace = debug(INPUT, 6).unwrap();
    for (line, condition, expected) in [
        (89, r#"Позиция.sku = "CABLE""#, vec![17, 21]),
        (89, "Сумма > 0", vec![21]),
        (89, "Сумма < 0", vec![]),
        (92, "Пара.Значение > Остатки[Пара.Ключ]", vec![24]),
        (92, "Пара.Значение <= Остатки[Пара.Ключ]", vec![23]),
        (93, "Движения.Количество() = 0", vec![25]),
    ] {
        let request = json!({"step":6,"line":line,"condition":condition});
        let found = matching_visits(INPUT, request.to_string().as_bytes()).unwrap();
        assert_eq!(found.step, trace.step);
        assert_eq!(found.line, line);
        assert_eq!(found.source_sha256, trace.source.sha256);
        assert_eq!(found.events, trace.events.len());
        assert_eq!(found.visits, expected);
    }
}

#[test]
fn conditional_visits_refuse_unknown_data_and_out_of_range_steps() {
    use rentgen_posting_core::bsl::condition::matching_visits;
    let request = |step, line, condition: &str| {
        json!({
            "step":step,"line":line,"condition":condition
        })
        .to_string()
    };
    let rejected = |raw: &str| matching_visits(INPUT, raw.as_bytes()).unwrap_err();
    for bad in [
        r#"[6,89,"Сумма = 0"]"#,
        r#"{"step":6,"step":6,"line":89,"condition":"Сумма = 0"}"#,
        r#"{"step":6,"line":89,"condition":"Сумма = 0","locals":{"Сумма":0}}"#,
        r#"{"step":6,"line":89,"condition":true}"#,
    ] {
        assert_eq!(rejected(bad), "INVALID_CONDITION");
    }
    for expr in [
        "",
        "Сумма",
        "Пара.Ключ = 1",
        "Сумма = Истина",
        "Сумма > 1\n",
    ] {
        assert_eq!(rejected(&request(6, 89, expr)), "INVALID_CONDITION");
    }
    let expr = "Сумма = 0";
    let limit = format!("{}{}", expr, " ".repeat(256 - expr.len()));
    assert!(matching_visits(INPUT, request(6, 89, &limit).as_bytes()).is_ok());
    assert_eq!(
        rejected(&request(6, 89, &(limit + " "))),
        "INVALID_CONDITION"
    );
    assert_eq!(
        rejected(&(" ".repeat(2048) + &request(6, 89, expr))),
        "INVALID_CONDITION"
    );
    assert_eq!(rejected(&request(6, 112, expr)), "LINE_NOT_REACHED");
    for step in [0, 65] {
        assert_eq!(rejected(&request(step, 89, expr)), "INVALID_STEP");
    }
    assert_eq!(
        matching_visits(b"{}", request(6, 89, expr).as_bytes()).unwrap_err(),
        "INVALID_SCENARIO"
    );
}
