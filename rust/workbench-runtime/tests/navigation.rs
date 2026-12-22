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
