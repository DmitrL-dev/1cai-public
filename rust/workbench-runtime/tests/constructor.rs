use rentgen_workbench_runtime::{
    attachment_hint, constructor_hint, digest, ConstructorHint, Error,
};
use serde_json::Value;

const SOURCE: &str = include_str!("../../platform-research/fixtures/ambiguous.bsl");
const ORACLE: &str = include_str!("../../platform-research/fixtures/expected.json");
const ATTACHED: &str = include_str!("../../platform-research/fixtures/attached.bsl");

#[test]
fn editor_jumps_from_utf16_caret_to_a_verified_connection_without_picking_a_class() {
    use rentgen_workbench_runtime::navigation::attachment::{return_to_call, target};
    use serde_json::json;
    let request = |text: &str, line: u32, character: u32, visible: bool| {
        let sha: String = digest(text.as_bytes())
            .iter()
            .map(|v| format!("{v:02x}"))
            .collect();
        json!({"line":line,"character":character,"sha256":sha,"visible_bom":visible}).to_string()
    };
    for ending in ["\n", "\r\n", "\r"] {
        let raw = format!("\u{feff}{}", ATTACHED.replace('\n', ending));
        for offset in [13, 17, 24] {
            let cursor = request(&raw, 8, offset, false);
            let found = target(cursor.as_bytes(), raw.as_bytes()).unwrap();
            assert_eq!(
                found,
                json!({"line":1,"character":4,"keyword":"ПодключитьВнешнююКомпоненту",
                "template":"Delivery","alias":"Route","candidates":["AddIn.Route.Fast","AddIn.Route.Standard"],
                "confirmed":false})
            );
            assert!(target(cursor.as_bytes(), ATTACHED.as_bytes()).is_err());
            let header: Value = serde_json::from_str(&cursor).unwrap();
            let end = 4 + "ПодключитьВнешнююКомпоненту".encode_utf16().count();
            for anchor in [13, offset, 27] {
                let back = json!({"sha256":header["sha256"],"visible_bom":false,
                "original":{"anchor":{"line":8,"character":anchor},"active":{"line":8,"character":offset}},
                "current":{"anchor":{"line":1,"character":4},"active":{"line":1,"character":end}}});
                let restore = |request: &Value| {
                    return_to_call(request.to_string().as_bytes(), raw.as_bytes())
                };
                assert_eq!(restore(&back).unwrap(), back["original"]);
                assert!(return_to_call(back.to_string().as_bytes(), ATTACHED.as_bytes()).is_err());
                for (key, value) in [
                    ("/current/anchor/character", 5),
                    ("/current/active/character", u32::MAX),
                    ("/current/active/line", 2),
                    ("/original/anchor/line", u32::MAX),
                    ("/original/anchor/character", 200),
                    ("/original/active/character", 5),
                ] {
                    let mut changed = back.clone();
                    *changed.pointer_mut(key).unwrap() = json!(value);
                    assert!(restore(&changed).is_err());
                }
            }
        }
        for offset in [4, 7, 12, 29] {
            let cursor = request(&raw, 8, offset, false);
            assert!(target(cursor.as_bytes(), raw.as_bytes()).unwrap().is_null());
        }
    }
    let flat = ATTACHED
        .lines()
        .skip(1)
        .take(8)
        .collect::<Vec<_>>()
        .join(" ");
    let text = format!("\u{feff}x = \"📦\"; {flat}");
    for visible in [false, true] {
        let shown = if visible { &text[..] } else { &text[3..] };
        let offset = |word: &str| shown.split_once(word).unwrap().0.encode_utf16().count() as u32;
        let cursor = request(&text, 0, offset("РассчитатьСрок") + 3, visible);
        let jump = target(cursor.as_bytes(), text.as_bytes()).unwrap();
        assert_eq!(jump["line"], 0);
        assert_eq!(jump["character"], offset("Подключить"));
        let split = request(&text, 0, offset("📦") + 1, visible);
        assert!(target(split.as_bytes(), text.as_bytes()).is_err());
        let header: Value = serde_json::from_str(&cursor).unwrap();
        let point = |character: u32| json!({"line":0,"character":character});
        let start = offset("Подключить");
        let end = start + "ПодключитьВнешнююКомпоненту".encode_utf16().count() as u32;
        let mut back = json!({"sha256":header["sha256"],"visible_bom":visible,
            "original":{"anchor":point(offset("📦")),"active":point(offset("РассчитатьСрок")+3)},
            "current":{"anchor":point(start),"active":point(end)}});
        let restore = |r: &Value| return_to_call(r.to_string().as_bytes(), text.as_bytes());
        assert_eq!(restore(&back).unwrap(), back["original"]);
        back["original"]["anchor"] = point(offset("📦") + 1);
        assert!(restore(&back).is_err());
    }
    for (line, pos) in [(8, 1000), (u32::MAX, 1), (8, u32::MAX)] {
        let request = request(ATTACHED, line, pos, false);
        assert!(target(request.as_bytes(), ATTACHED.as_bytes()).is_err());
    }
    assert!(target(b"{}", ATTACHED.as_bytes()).is_err());
    assert!(target(b"{}", &vec![0; 1 + (1 << 20)]).is_err());
    assert!(return_to_call(b"{}", ATTACHED.as_bytes()).is_err());
    assert!(return_to_call(&[0; 513], ATTACHED.as_bytes()).is_err());
    assert!(return_to_call(b"{}", &vec![0; 1 + (1 << 20)]).is_err());
}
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
