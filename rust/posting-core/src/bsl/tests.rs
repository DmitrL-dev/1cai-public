use super::*;
use crate::replay;

const INPUT: &[u8] = include_bytes!("../../fixtures/expense.json");
const EXPECTED: &[u8] = include_bytes!("../../fixtures/expected.json");

fn fixture() -> Scenario {
    decode(INPUT, MAX_SCENARIO).unwrap()
}

#[test]
fn source_and_all_decisions_are_bound_to_the_client_module() {
    let actual = inspect(INPUT).unwrap();
    let manual: Report = serde_json::from_slice(EXPECTED).unwrap();
    assert_eq!(actual.report, manual);
    assert_eq!(actual.decisions.len(), 10);
    assert_eq!(
        actual.source.sha256,
        format!("{:x}", Sha256::digest(MODULE.as_bytes()))
    );
    let lines: Vec<_> = MODULE.lines().collect();
    let begin = actual.source.first_line - 1;
    let fragment: Vec<_> = actual.source.text.lines().collect();
    assert_eq!(lines[begin - 1], START);
    assert_eq!(&lines[begin..begin + fragment.len()], fragment);
    assert_eq!(lines[begin + fragment.len()], END);
    for (step, &line) in manual.trace.steps.iter().zip(&actual.decisions) {
        assert_eq!(
            lines[line - 1].trim(),
            format!("Возврат \"{}\";", step.status)
        );
    }
    assert!(actual.explain().unwrap().comparison.matched);
}

#[test]
fn editing_the_bsl_quantity_changes_the_stock_and_is_detected() {
    // No change to either the input or the reference ledger. The cable has
    // two lines on the first invoice, hence a difference of two thousandths.
    let changed = MODULE.replacen("Сумма + Позиция.milli", "Сумма + Позиция.milli + 1", 1);
    let evaluated = evaluate(&changed, fixture()).unwrap();
    let baseline = replay(INPUT).unwrap();
    assert_eq!(baseline.trace.steps[0].balances[0].milli, 107_500);
    assert_eq!(evaluated.report.trace.steps[0].balances[0].milli, 107_498);
    assert_ne!(evaluated.source.sha256, extract(MODULE).unwrap().sha256);
    let detail = evaluated.explain().unwrap();
    assert!(!detail.comparison.matched);
    assert_eq!(
        detail.comparison.path.as_deref(),
        Some("$.trace.steps[0].balances[0].milli")
    );
}

#[test]
fn the_actual_return_site_survives_identical_status_text_and_shifted_source() {
    let baseline = inspect(INPUT).unwrap();
    let duplicate = MODULE.replacen("\"STALE_REVISION\"", "\"ALREADY_POSTED\"", 1);
    let changed = format!("// offset\n{}", duplicate).replace('\n', "\r\n");
    let result = evaluate(&changed, fixture()).unwrap();
    assert_eq!(result.report.trace.steps[1].status, "ALREADY_POSTED");
    assert_eq!(result.report.trace.steps[2].status, "ALREADY_POSTED");
    assert_ne!(result.decisions[1], result.decisions[2]);
    for step in [2, 3] {
        let trace = debugger::record(&changed, fixture(), step).unwrap();
        let last = trace.events.last().unwrap();
        assert_eq!(last.line, result.decisions[step - 1]);
        assert_eq!(last.stack[1].line, 49);
        assert_eq!(trace.source.sha256, result.source.sha256);
    }
    for (now, old) in result.decisions.iter().zip(baseline.decisions) {
        assert_eq!(*now, old + 1);
    }
    assert_eq!(
        result.explain().unwrap().comparison.path.as_deref(),
        Some("$.trace.steps[1].status")
    );
}

#[test]
fn recording_reads_changed_arithmetic_from_the_vm_and_keeps_full_precision() {
    let changed = MODULE.replacen("Сумма + Позиция.milli", "Сумма + Позиция.milli + 1", 1);
    let trace = debugger::record(&changed, fixture(), 6).unwrap();
    let last = trace.events.last().unwrap();
    assert_eq!(last.locals["Пара.Значение"], 110_002);
    assert_eq!(last.locals["Остатки[Пара.Ключ]"], 107_498);

    let mut large = fixture();
    large.commands.truncate(1);
    large.commands[0].lines = vec![
        crate::model::Line {
            sku: "CABLE".into(),
            milli: 999_999_999_999,
        };
        32
    ];
    let trace = debugger::record(MODULE, large, 1).unwrap();
    let last = trace.events.last().unwrap();
    assert_eq!(last.line, 93);
    assert_eq!(last.locals["Пара.Значение"], 31_999_999_999_968_i64);
    assert_eq!(last.locals["Остатки[Пара.Ключ]"], 120_000);
}

#[test]
fn an_excessive_recording_is_rejected_instead_of_truncating_the_selected_call() {
    let start = "Если Действие.expected_revision";
    // JSON escapes each control byte as six ASCII bytes. These three locals
    // alone exceed the byte budget in 500 statements, below the event cap.
    let wide = ["Сумма", "Объем", "Дельта"]
        .map(|name| format!("{name} = \"{}\";\n", "\u{1}".repeat(128)))
        .concat();
    for prefix in ["N = 1;\n".repeat(768), wide + &"N = 1;\n".repeat(500)] {
        let changed = MODULE.replacen(start, &(prefix + start), 1);
        assert_eq!(
            evaluate(&changed, fixture()).unwrap().report,
            replay(INPUT).unwrap()
        );
        assert_eq!(
            debugger::record(&changed, fixture(), 1).unwrap_err(),
            "BSL_LIMIT"
        );
    }
}

#[test]
fn equal_fields_in_an_array_do_not_qualify_as_a_record() {
    let original = r#"Возврат Новый Структура("schema,warehouse,steps", "rentgen.expense.trace/1", Сценарий.warehouse, Шаги);"#;
    let changed = MODULE.replacen(
        original,
        r#"Ответ = Новый Массив;
        Ответ.Добавить("rentgen.expense.trace/1");
        Ответ.Добавить(Сценарий.warehouse);
        Ответ.Добавить(Шаги);
        Возврат Ответ;"#,
        1,
    );
    assert_ne!(changed, MODULE);
    assert_eq!(evaluate(&changed, fixture()).unwrap_err(), OUTPUT);
}

#[test]
fn no_silent_fallback_to_the_ledger_or_an_unbounded_source() {
    for module in [
        MODULE.replace(START, ""),
        MODULE.replace(END, ""),
        format!("{MODULE}\n{START}"),
        format!("{END}\n{MODULE}"),
        MODULE.replacen("Функция РассчитатьШаги(", "Функция ДругоеИмя(", 1),
    ] {
        assert_eq!(evaluate(&module, fixture()).unwrap_err(), INVALID);
    }
    let unsupported = MODULE.replace("Новый Соответствие", "Новый НеизвестныйТип");
    assert_eq!(
        evaluate(&unsupported, fixture()).unwrap_err(),
        "BSL_RUNTIME"
    );
    let bad = MODULE.replace("Сумма + Позиция.milli", "Сумма * Позиция.milli");
    assert_eq!(evaluate(&bad, fixture()).unwrap_err(), "BSL_SYNTAX");
    let truncated = MODULE.replace("Возврат \"OK\";", "Возврат Неопределено;");
    assert_eq!(evaluate(&truncated, fixture()).unwrap_err(), OUTPUT);
    for invalid in [EXPECTED, b"{}", b"[]", b"null"] {
        assert_eq!(inspect(invalid).unwrap_err(), "INVALID_SCENARIO");
    }
}
