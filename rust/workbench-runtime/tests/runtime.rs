use rentgen_workbench_index::{Limits, Target, Unresolved};
use rentgen_workbench_runtime::*;
fn runtime() -> Runtime {
    Runtime::new(
        [1; 32],
        Limits {
            modules: 4,
            facts: 32,
        },
    )
}
fn edit<'a>(path: &'a str, text: &'a str) -> Edit<'a> {
    Edit {
        path,
        content: Some((digest(text.as_bytes()), Some(text))),
    }
}
const PATH: &str = "base/a.bsl";
#[test]
fn positions_and_lexical_boundaries() {
    let mut r = runtime();
    let src="\u{feff}// Процедура Ложная()\r\nАсинх Процедура Имя(\nЗнач А=\"()\") Экспорт\nСтр=\"проверка \"\"Тест()\"\"\n|Функция Фантом()\";\n  Модуль.Вызов(); Локальная(); Новый Тип();\nМ[0].Метод(); А.Б.В();\nКонецПроцедуры\nВне();";
    let batch = r
        .apply(r.index().revision(), [edit(PATH, src)], || true)
        .unwrap();
    let (m, b) = r
        .index()
        .lookup(batch.update.revision, PATH)
        .unwrap()
        .unwrap();
    assert_eq!(m.definitions.len(), 1);
    let d = m.definitions["имя"].as_ref().unwrap();
    assert_eq!((d.line, d.exported), (2, true));
    assert_eq!(m.sites.len(), 4);
    assert_eq!((m.sites[0].line, m.sites[0].column), (6, 3));
    assert_eq!(m.sites[1].column, 19);
    assert_eq!(m.sites[1].target, Target::Direct(key("локальная")));
    assert_eq!(b[2], Err(Unresolved::ComputedReceiver));
    assert_eq!(b[3], Err(Unresolved::UnsupportedReceiver));
}
#[test]
fn delta_is_atomic_and_scans_only_new_content() {
    let mut r = runtime();
    let rev = r.index().revision();
    let a = edit(PATH, "Procedure A()\nEndProcedure");
    let first = r.apply(rev, [a], || true).unwrap();
    assert_eq!(first.scanned, 1);
    let rev1 = first.update.revision;
    let sha = r.index().lookup(rev1, PATH).unwrap().unwrap().0.digest;
    assert!(matches!(r.apply(rev, [], || true), Err(Error::Stale)));
    let same = Edit {
        path: PATH,
        content: Some((sha, None)),
    };
    let second = r
        .apply(rev1, [same, edit("addon/a.bsl", "")], || true)
        .unwrap();
    assert_eq!(second.scanned, 1);
    let rev2 = second.update.revision;
    for bad in [
        Edit {
            path: "base/b.bsl",
            content: Some((sha, Some(""))),
        },
        edit("BASE/A.bsl", ""),
        edit("../x.bsl", ""),
        Edit {
            path: "base/c.bsl",
            content: Some((sha, None)),
        },
    ] {
        assert!(matches!(
            r.apply(rev2, [edit(PATH, ""), bad], || true),
            Err(Error::BadDelta)
        ));
    }
    assert!(matches!(
        r.apply(rev2, [edit(PATH, "")], || false),
        Err(Error::Cancelled)
    ));
    assert_eq!(r.index().lookup(rev2, PATH).unwrap().unwrap().0.digest, sha);
    let last = r
        .apply(
            rev2,
            [Edit {
                path: PATH,
                content: None,
            }],
            || true,
        )
        .unwrap();
    assert_eq!(last.scanned, 0);
    assert!(r
        .index()
        .lookup(last.update.revision, PATH)
        .unwrap()
        .is_none());
}

#[test]
fn computed_receiver_survives_intermediate_properties() {
    let mut rt = runtime();
    let source = "Procedure Main()\nA().B.C(); List[0].Item.Run(); Plain.Item.Run();\nEndProcedure";
    let rev = rt
        .apply(rt.index().revision(), [edit(PATH, source)], || true)
        .unwrap()
        .update
        .revision;
    let (m, b) = rt.index().lookup(rev, PATH).unwrap().unwrap();
    assert_eq!(b.len(), 4);
    assert_eq!(m.sites[0].column, m.sites[1].column);
    assert_eq!(b[1], Err(Unresolved::ComputedReceiver));
    assert_eq!(b[2], Err(Unresolved::ComputedReceiver));
    assert_eq!(b[3], Err(Unresolved::UnsupportedReceiver));
}
#[test]
fn path_validation_and_folding_keep_exact_boundaries_for_inventory_keys() {
    use rentgen_workbench_runtime::path_key;
    for (a, b) in [
        ("Base/Ёж/ФОРМА.bsl", "base/ёж/форма.bsl"),
        ("B/e\u{301}/Straße", "b/é/strasse"),
        ("A/Документ/XML", "a/документ/xml"),
    ] {
        assert_eq!(path_key(a).unwrap().as_ref(), b);
    }
    for path in [
        "",
        "missing",
        "/x",
        "а/",
        "b//c",
        "b/./d",
        "b/../e",
        "слой/д:о",
        "слой/яч\\ейка",
        "слой/п\0уть",
    ] {
        assert!(path_key(path).is_err());
    }
    let limit = format!("b/{}x", "я".repeat(2175));
    assert_eq!(limit.len(), 4353);
    assert!(path_key(&limit).is_ok());
    assert!(path_key(&(limit + "y")).is_err());
}

#[test]
fn source_paths_keep_exact_spelling_and_the_index_boundaries() {
    for (layer, relative) in [
        ("base", "a.bsl"),
        ("Base", "A.bsl"),
        ("Ёж", "ФОРМА/Модуль.bsl"),
        ("addon", "e\u{301}/Straße"),
        ("addon", "é/strasse"),
        ("B", "🧾/Печать.bsl"),
        ("", "file"),
        ("base", ""),
        ("base", "/file"),
        ("..", "file"),
        ("base", "file/"),
        ("base", "a//b"),
        ("base", "a/./b"),
        ("base", "../file"),
        ("base", "a:b"),
        ("base", "a\\b"),
        ("base", "a\0b"),
    ] {
        let joined = format!("{layer}/{relative}");
        let path = source_path(layer, relative);
        assert_eq!(path.is_ok(), path_key(&joined).is_ok());
        if let Ok(raw) = path {
            assert_eq!(raw, joined);
        }
    }
    // Moving the layer separator still makes a different, invalid reference.
    assert!(source_path("base/other", "module.bsl").is_err());
    assert_eq!(
        source_path("base", "other/module.bsl").unwrap(),
        "base/other/module.bsl"
    );
    let edge = "я".repeat(2174);
    assert_eq!(source_path("base", &edge).unwrap().len(), 4353);
    assert!(source_path("base", &(edge + "x")).is_err());
    assert!(source_path(&"x".repeat(4353), "file").is_err());
}
