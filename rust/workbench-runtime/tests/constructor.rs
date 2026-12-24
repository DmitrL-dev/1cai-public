use rentgen_workbench_runtime::{
    attachment_hint, constructor_hint, digest, ConstructorHint, Error,
};
use serde_json::Value;

const SOURCE: &str = include_str!("../../platform-research/fixtures/ambiguous.bsl");
const ORACLE: &str = include_str!("../../platform-research/fixtures/expected.json");
const ATTACHED: &str = include_str!("../../platform-research/fixtures/attached.bsl");

#[test]
fn only_adjacent_literal_native_attachment_can_explain_both_candidates() {
    let run = |src: &str| {
        attachment_hint(src, digest(src.as_bytes()), 9, 14, || true)
            .unwrap()
            .is_some()
    };
    let hash = digest(ATTACHED.as_bytes());
    let site = attachment_hint(ATTACHED, hash, 9, 14, || true)
        .unwrap()
        .unwrap();
    assert_eq!(
        (site.template, site.alias, site.line, site.column),
        ("Delivery", "Route", 2, 5)
    );
    assert_eq!(site.call.method, "РассчитатьСрок");
    assert_eq!(
        site.call
            .candidates
            .iter()
            .map(|x| (x.name, x.line))
            .collect::<Vec<_>>(),
        [("AddIn.Route.Fast", 4), ("AddIn.Route.Standard", 6)]
    );
    assert!(run(&ATTACHED.replace('\n', "\r\n")));
    for (from, to) in [
        ("ОбщийМакет.Delivery", "Другое.Delivery"),
        ("ОбщийМакет.Delivery", "ОбщийМакет.Delivery.A"),
        (
            "ПодключитьВнешнююКомпоненту",
            "Модуль.ПодключитьВнешнююКомпоненту",
        ),
        (
            "ПодключитьВнешнююКомпоненту",
            "// ПодключитьВнешнююКомпоненту",
        ),
        ("ТипВнешнейКомпоненты.Native", "ТипВнешнейКомпоненты.COM"),
        ("AddIn.Route.Fast", "AddIn.Other.Fast"),
        ("AddIn.Route.Standard", "AddIn.Route.Standard.More"),
        ("\"Route\"", "Псевдоним"),
        ("Если Экспресс", "Обновить(); Если Экспресс"),
    ] {
        assert!(!run(&ATTACHED.replace(from, to)), "{from}");
    }
    assert_eq!(
        attachment_hint(ATTACHED, [0; 32], 9, 14, || true),
        Err(Error::Stale)
    );
    let mut calls = 0;
    assert_eq!(
        attachment_hint(ATTACHED, hash, 9, 14, || {
            calls += 1;
            calls == 1
        }),
        Err(Error::Cancelled)
    );
}

#[test]
fn literal_attachment_uses_the_requested_method_only() {
    let src="AttachAddIn(\"CommonTemplate.Delivery\",\"Route\",AddInType.Native);\nx=New(\"AddIn.Route.Order\");\nx.Check();";
    let at = |n| attachment_hint(src, digest(src.as_bytes()), 3, n, || true).unwrap();
    assert_eq!(at(3).unwrap().call.candidates[0].name, "AddIn.Route.Order");
    assert!(at(1).is_none());
}

fn find<'a>(source: &'a str, method: &str) -> Option<ConstructorHint<'a>> {
    let (row, text) = source
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains(method))
        .unwrap();
    let col = text.split_once(method).unwrap().0.chars().count();
    constructor_hint(
        source,
        digest(source.as_bytes()),
        row as u32 + 1,
        col as u32 + 1,
        || true,
    )
    .unwrap()
}

#[test]
fn own_fixture_retains_both_candidates_and_their_origins() {
    let spec: Value = serde_json::from_str(ORACLE).unwrap();
    let spec = &spec["bsl"];
    let hint = constructor_hint(
        SOURCE,
        digest(SOURCE.as_bytes()),
        spec["line"].as_u64().unwrap() as u32,
        14,
        || true,
    )
    .unwrap()
    .unwrap();
    assert_eq!(hint.method, spec["method"].as_str().unwrap());
    assert_eq!(hint.receiver, "Доставка");
    let mut actual = hint.candidates.iter().map(|c| c.name).collect::<Vec<_>>();
    actual.sort();
    assert_eq!(serde_json::json!(actual), spec["candidates"]);
    assert_eq!(
        hint.candidates.iter().map(|c| c.line).collect::<Vec<_>>(),
        [3, 5]
    );
    assert!(spec["confirmed"].is_null());
}

#[test]
fn direct_and_conditional_hints_use_bsl_lexing() {
    let direct = "// object = New(\"Wrong\");\r\nObjectRef = New(\"AddIn.Route.Orders\");\r\nobjectREF.OpenOrder();";
    assert_eq!(
        find(direct, "OpenOrder").unwrap().candidates[0].name,
        "AddIn.Route.Orders"
    );
    let text = "If flag Then v=\"A\"; Else V=\"B\"; EndIf; o=New(v); O.Ping(x);";
    assert_eq!(find(text, "Ping").unwrap().candidates.len(), 2);
    let cyrillic = SOURCE
        .replace("Компонента);", "компонента);")
        .replace("Иначе", "Иначе // Выбор");
    assert_eq!(
        find(&cyrillic, "РассчитатьСрок").unwrap().candidates.len(),
        2
    );
}

#[test]
fn never_guess_across_writes_or_inside_a_comment() {
    for (from, to) in [
        ("Иначе", "ИначеЕсли Выбор Тогда"),
        ("КонецЕсли;", "КонецЕсли; Компонента = Получить();"),
        ("Новый(Компонента)", "Новый(Чужая)"),
        ("Новый(Компонента)", "Новый(Компонента + Суффикс)"),
        ("Доставка.", "Другая."),
        ("Доставка.", "// Доставка."),
        ("ОбычнаяДоставка", "../bad"),
        ("Доставка =", "Запись.Доставка ="),
    ] {
        assert!(
            find(&SOURCE.replace(from, to), "РассчитатьСрок").is_none(),
            "{to}"
        );
    }
}

#[test]
fn exact_position_digest_limits_and_cancellation() {
    let id = digest(SOURCE.as_bytes());
    let call = |line, column| constructor_hint(SOURCE, id, line, column, || true);
    assert_eq!(call(8, 13), Ok(None));
    assert_eq!(call(0, 0), Err(Error::BadDelta));
    assert_eq!(
        constructor_hint(SOURCE, [0; 32], 8, 14, || true),
        Err(Error::Stale)
    );
    assert_eq!(
        constructor_hint(&" ".repeat((1 << 20) + 1), id, 8, 14, || true),
        Err(Error::Capacity)
    );
    for allowed in [0, 1] {
        let mut checks = 0;
        let result = constructor_hint(SOURCE, id, 8, 14, || {
            checks += 1;
            checks <= allowed
        });
        assert_eq!(result, Err(Error::Cancelled));
    }
}
