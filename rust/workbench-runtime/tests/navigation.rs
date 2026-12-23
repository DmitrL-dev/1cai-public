use rentgen_workbench_runtime::navigation::*;
use serde_json::{json, Value};
const CODE: &str = "\u{feff}// Проверка\r\nПроцедура ПриОткрытии()\r\nКонецПроцедуры";
fn request(text: &str) -> Value {
    let reference = |path: &str| {
        json!({"snapshot":{"project_id":"a","snapshot_id":"a".repeat(64),"manifest_hash":"a".repeat(64)},
    "layer_id":"base","relative_path":path,"raw_sha256":format!("{:x}",sha2_hash(text))})
    };
    json!({"owner":reference("Documents/Order.xml"),"form":reference("Documents/Order/Forms/Item/Ext/Form.xml"),
    "module":reference("Documents/Order/Forms/Item/Ext/Form/Module.bsl"),"events":["приОткрытии"],"handler":"приОткрытии"})
}
fn sha2_hash(text: &str) -> impl std::fmt::LowerHex {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())
}
fn parse(v: Value) -> Request {
    serde_json::from_value(v).unwrap()
}
fn edt(text: &str) -> Value {
    let mut v = request(text);
    v["owner"]["relative_path"] = json!("Catalogs/Products/Products.mdo");
    v["form"]["relative_path"] = json!("Catalogs/Products/Forms/Item/Form.form");
    v["module"]["relative_path"] = json!("Catalogs/Products/Forms/Item/Module.bsl");
    v.as_object_mut().unwrap().remove("events");
    v.as_object_mut().unwrap().remove("handler");
    v
}
fn form(inner: &str) -> String {
    format!(r#"<form:Form xmlns:form="http://g5.1c.ru/v8/dt/form">{inner}</form:Form>"#)
}

#[test]
fn edt_uses_the_handler_name_and_exact_sibling_module() {
    let pair = "<handlers><event>OnOpen</event><name>ПриОткрытии</name></handlers>";
    let text = form(&format!("<items><name>Other</name>{pair}</items>{pair}"));
    let mut raw = edt(&text);
    let req = parse(raw.clone());
    let value = req.edt_handlers(&text).unwrap();
    assert_eq!(value.events, ["ПриОткрытии"]);
    assert!(!value.truncated);
    assert_eq!(
        req.edt_handlers("wrong").unwrap_err(),
        "CONTENT_HASH_MISMATCH"
    );
    assert_eq!(
        Session::default().locate(&req, None),
        Err("INVALID_FORM_BINDING")
    );
    raw["events"] = json!(value.events);
    raw["handler"] = json!("ПриОткрытии");
    raw["module"]["raw_sha256"] = json!(format!("{:x}", sha2_hash(CODE)));
    assert_eq!(
        Session::default().locate(&parse(raw.clone()), Some(CODE)),
        Ok((1, true))
    );
    for (pointer, changed) in [
        ("/handler", "OnOpen"),
        ("/owner/relative_path", "Catalogs/Products/Other.mdo"),
        (
            "/module/relative_path",
            "Catalogs/Products/Forms/List/Module.bsl",
        ),
        (
            "/form/relative_path",
            "Catalogs/Products/Forms/Item/Ext/Form.xml",
        ),
        ("/form/layer_id", "other"),
    ] {
        let mut wrong = raw.clone();
        *wrong.pointer_mut(pointer).unwrap() = json!(changed);
        assert_eq!(
            Session::default().locate(&parse(wrong), Some(CODE)),
            Err("INVALID_FORM_BINDING")
        );
    }
}

#[test]
fn edt_rejects_invalid_xml_and_bounds_results() {
    for text in [
        "<Form/>".into(),
        format!("<!DOCTYPE Form>{}", form("")),
        form("<handlers><event>A</event></handlers>"),
        form("<handlers><name>X()</name><event>A</event></handlers>"),
        form("<handlers><name>X</name><event>A</event><name>Y</name></handlers>"),
        form("<handlers><event>A</event><name><name>B</name></name></handlers>"),
        form(&("<x>".repeat(129) + &"</x>".repeat(129))),
        form("") + &form(""),
    ] {
        assert_eq!(
            parse(edt(&text)).edt_handlers(&text).unwrap_err(),
            "INVALID_EDT_FORM"
        );
    }
    let text = form(
        &(0..201)
            .map(|i| format!("<handlers><event>E</event><name>N{i}</name></handlers>"))
            .collect::<String>(),
    );
    let value = parse(edt(&text)).edt_handlers(&text).unwrap();
    assert_eq!(value.events.len(), 200);
    assert!(value.truncated);
}

#[test]
fn folding_preserves_full_unicode_rules() {
    use caseless::Caseless;
    use rentgen_workbench_runtime::key;
    use unicode_normalization::UnicodeNormalization;
    for name in [
        "Ascii_9",
        "СкладЁж",
        "АБВЯабвя",
        "Склад/Е\u{308}ж",
        "Straße",
        "İ",
        "Σς",
    ] {
        assert_eq!(
            &*key(name),
            name.nfc().default_case_fold().collect::<String>()
        );
    }
}

#[test]
fn local_index_and_graph_agree_on_multiline_and_damaged_input() {
    use rentgen_workbench_index::Limits;
    use rentgen_workbench_runtime::{digest, path_key, Edit, Runtime};
    let path = "base/common.bsl";
    for eol in ["\r", "\n", "\r\n"] {
        for sample in [
            "Async Procedure\n CrossLine\n(Arg) Export",
            "Асинх фУнКцИя Ёж(Знач Я = \")\"\"(\") Экспорт",
            "Procedure A(\n Name=Foo(1,2),\n // )\n B='20201225')",
            "Procedure A(\nProcedure B()\nEndProcedure",
            "Procedure Пример() Export\nПроцедура ПРИМЕР()",
            "x=\"one\nProcedure Ghost()\n|\";\n\u{a0}Function _Real()",
            "X=1/2; // \"\nX='2012';\nProcedure Y()",
            "Procedure foo( Bad ] )\nFunction B()",
            "Async Async Function Nope()\nProcedure(",
            "Асинх\nПроцедура ПриОткрытии()\nКонецПроцедуры",
        ] {
            let text = sample.replace('\n', eol);
            let mut runtime = Runtime::new(
                [1; 32],
                Limits {
                    modules: 1,
                    facts: 100,
                },
            );
            let edit = Edit {
                path,
                content: Some((digest(text.as_bytes()), Some(&text))),
            };
            let rev = runtime
                .apply(runtime.index().revision(), [edit], || true)
                .unwrap()
                .update
                .revision;
            let (m, _) = runtime
                .index()
                .lookup(rev, &path_key(path).unwrap())
                .unwrap()
                .unwrap();
            assert!(agrees_with_graph(m, &text).unwrap(), "{text:?}");
        }
    }
}
#[test]
fn snapshot_and_digest_are_mandatory() {
    let mut s = Session::default();
    let a = parse(request(CODE));
    assert_eq!(s.locate(&a, None), Err("NEED_SOURCE"));
    assert_eq!(s.locate(&a, Some("bad")), Err("CONTENT_HASH_MISMATCH"));
    assert_eq!(s.locate(&a, Some(CODE)), Ok((1, true)));
    assert_eq!(s.locate(&a, None), Ok((1, false)));
    assert_eq!(
        s.locate(&parse(request("different")), None),
        Err("SOURCE_REF_MISMATCH")
    );
    for (ptr, replacement) in [
        ("/owner/relative_path", "Documents/Orders.xml"),
        ("/form/layer_id", "addon"),
        ("/module/snapshot/project_id", "b"),
        ("/form/snapshot/manifest_hash", "bad"),
        ("/handler", "Other"),
        (
            "/module/relative_path",
            "Documents/Order/Forms/Other/Ext/Form/Module.bsl",
        ),
    ] {
        let mut v = request(CODE);
        *v.pointer_mut(ptr).unwrap() = json!(replacement);
        assert_eq!(s.locate(&parse(v), None), Err("INVALID_FORM_BINDING"));
    }
    let mut v = request(CODE);
    for field in ["owner", "form", "module"] {
        v[field]["snapshot"]["project_id"] = json!("next")
    }
    assert_eq!(s.locate(&parse(v), None), Err("NEED_SOURCE"));
}
#[test]
fn never_guess() {
    assert!(linked(
        "CommonForms/F.xml",
        "CommonForms/F/Ext/Form.xml",
        "CommonForms/F/Ext/Form/Module.bsl"
    ));
    for (text, error) in [
        (format!("{CODE}\n{CODE}"), "AMBIGUOUS_FORM_HANDLER"),
        (String::new(), "FORM_HANDLER_NOT_FOUND"),
    ] {
        assert_eq!(
            Session::default().locate(&parse(request(&text)), Some(&text)),
            Err(error)
        );
    }
}

#[test]
fn unchanged_facts_require_fresh_same_project_admission() {
    let mut s = Session::default();
    let next = |text: &str, snapshot: &str| {
        let mut v = request(text);
        for field in ["owner", "form", "module"] {
            for key in ["snapshot_id", "manifest_hash"] {
                v[field]["snapshot"][key] = json!(snapshot.repeat(64));
            }
        }
        parse(v)
    };
    assert_eq!(s.locate(&next(CODE, "a"), Some(CODE)), Ok((1, true)));
    assert_eq!(s.locate(&next(CODE, "b"), None), Ok((1, false)));
    let changed = CODE.split_once('\n').unwrap().1;
    assert_eq!(s.locate(&next(changed, "c"), None), Err("NEED_SOURCE"));
    assert_eq!(s.locate(&next(changed, "c"), Some(changed)), Ok((0, true)));
}

#[test]
fn comments_and_mixed_newlines_do_not_create_handlers() {
    for eol in ["\n", "\r", "\r\n"] {
        let text = [
            "\u{feff}// Процедура ПриОткрытии()",
            "X = \"text",
            "Процедура ПриОткрытии()",
            "|\";",
            "Асинх Процедура ПриОткрытии(Знач П = \"()\") Экспорт",
            "КонецПроцедуры",
            "// Процедура ПриОткрытии()",
        ]
        .join(eol);
        assert_eq!(
            Session::default().locate(&parse(request(&text)), Some(&text)),
            Ok((4, true))
        );
    }
}

#[test]
fn rejected_inputs_never_flush_or_publish_declarations() {
    let mut session = Session::default();
    let req = parse(request(CODE));
    assert_eq!(session.locate(&req, Some(CODE)), Ok((1, true)));
    let mut v = request(CODE);
    for field in ["owner", "form", "module"] {
        v[field]["snapshot"]["project_id"] = json!("new-project");
    }
    let other = parse(v);
    assert_eq!(
        session.locate(&other, Some("changed")),
        Err("CONTENT_HASH_MISMATCH")
    );
    assert_eq!(
        session.locate(&other, Some(&"x".repeat(1048577))),
        Err("DOCUMENT_SIZE_LIMIT")
    );
    assert_eq!(session.locate(&other, None), Err("NEED_SOURCE"));
    assert_eq!(session.locate(&req, None), Ok((1, false)));
}
