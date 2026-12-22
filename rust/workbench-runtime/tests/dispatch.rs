use rentgen_workbench_index::{DispatchKind::*, Limits, Receiver, Unresolved::*};
use rentgen_workbench_runtime::{digest, key, Edit, Runtime};

fn runtime() -> Runtime {
    Runtime::new(
        [3; 32],
        Limits {
            modules: 10,
            facts: 128,
        },
    )
}
fn edit<'a>(path: &'a str, source: &'a str) -> Edit<'a> {
    Edit {
        path,
        content: Some((digest(source.as_bytes()), Some(source))),
    }
}
const MAIN: &str = "base/a.bsl";
const MODULE: &str = "base/CommonModules/Api/Ext/Module.bsl";
const EXPORTED: &str = "Procedure Run() Export\nEndProcedure";

#[test]
fn dynamic_candidates_follow_exports_and_ambiguity_without_static_edges() {
    let mut live = runtime();
    let text = "Процедура Тест()\n Выполнить(\"API.Run(\"\"arg\"\");\");\r\nВычислить(\"Тест()\");\nКонецПроцедуры";
    let first = live
        .apply(live.index().revision(), [edit(MAIN, text)], || true)
        .unwrap()
        .update
        .revision;
    let (m, edges) = live.index().lookup(first, MAIN).unwrap().unwrap();
    assert!(edges.is_empty());
    assert_eq!(m.dynamic.len(), 2);
    assert_eq!(
        (m.dynamic[0].kind, m.dynamic[0].line, m.dynamic[0].column),
        (Execute, 2, 2)
    );
    assert_eq!(m.dynamic[1].kind, Eval);
    assert_eq!(
        live.index()
            .candidate(first, MAIN, 1)
            .unwrap()
            .unwrap()
            .line,
        1
    );
    assert_eq!(
        live.index().candidate(first, MAIN, 0).unwrap(),
        Err(UnknownReceiver)
    );
    let other = "addon/CommonModules/Api/Ext/Module.bsl";
    for (change, expected) in [
        (edit(MODULE, "Procedure Run()"), Some(NotExported)),
        (edit(MODULE, EXPORTED), None),
        (edit(other, EXPORTED), Some(AmbiguousReceiver)),
        (
            Edit {
                path: MODULE,
                content: None,
            },
            None,
        ),
        (
            edit(other, "Procedure RUN() Export\nFunction Run()"),
            Some(AmbiguousTarget),
        ),
    ] {
        let next = live
            .apply(live.index().revision(), [change], || true)
            .unwrap()
            .update
            .revision;
        assert!(live.index().candidate(first, MAIN, 0).is_err());
        assert_eq!(
            live.index().candidate(next, MAIN, 0).unwrap().err(),
            expected
        );
    }
}

#[test]
fn callbacks_nested_arguments_private_handlers_and_runtime_values() {
    let text = r#"Procedure Main()
    N = Новый ОписаниеОповещения("Ready", ЭтотОбъект, F(1,2), "Fail", ЭтаФорма);
    AttachIdleHandler("Ready", 1);
    New NotifyDescription("Other", Object);
    Execute("Hidden()" + suffix);
    Eval(expr);
    Execute("A(); B()");
    A().Run(); Table[0].Item.DoIt(); Root.Child.Call();
    // Execute("FalseHit()");
    s = "Eval(""Fake()"")";
    Obj.Eval("NotDynamic()");
EndProcedure
Procedure Ready() Export
EndProcedure
Procedure Fail()
EndProcedure"#;
    let mut live = runtime();
    let rev = live
        .apply(live.index().revision(), [edit(MAIN, text)], || true)
        .unwrap()
        .update
        .revision;
    let (m, _) = live.index().lookup(rev, MAIN).unwrap().unwrap();
    let calls = &m.dynamic;
    assert_eq!(
        calls.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [
            Notification,
            ErrorHandler,
            IdleHandler,
            Notification,
            Execute,
            Eval,
            Execute,
            Computed,
            Computed,
            Chained
        ]
    );
    assert_eq!(calls[0].receiver, Receiver::ThisObject);
    assert_eq!(
        live.index().candidate(rev, MAIN, 0).unwrap().unwrap().line,
        13
    );
    assert_eq!(
        live.index().candidate(rev, MAIN, 1).unwrap(),
        Err(NotExported)
    );
    assert_eq!(calls[3].receiver, Receiver::Unknown);
    assert!(calls[4..7].iter().all(|d| d.name.is_none()));
    assert_eq!(calls[7].name, Some(key("Run")));
    assert!(calls[7..].iter().all(|d| d.receiver == Receiver::Unknown));
}

#[test]
fn incomplete_dispatch_and_end_markers_do_not_leak() {
    let text = "Функция А()\nВыполнить(\"А()\" +\nКонецФункции\nВыполнить(\"А()\");";
    let mut live = runtime();
    let rev = live
        .apply(live.index().revision(), [edit(MAIN, text)], || true)
        .unwrap()
        .update
        .revision;
    let (m, _) = live.index().lookup(rev, MAIN).unwrap().unwrap();
    assert_eq!(m.dynamic.len(), 1);
    assert_eq!(m.dynamic[0].name, None);
}

#[test]
fn background_jobs_require_a_literal_pair_and_a_known_dispatcher() {
    let mut live = runtime();
    let text = r#"Procedure Start()
ФоновыеЗадания.Выполнить("Api.Work", Параметры);
BackgroundJobs.Execute("Api." + Method);
Other.Execute("Api.Work");
EndProcedure"#;
    let rev = live
        .apply(
            live.index().revision(),
            [edit(MAIN, text), edit(MODULE, "Procedure Work() Export")],
            || true,
        )
        .unwrap()
        .update
        .revision;
    let (m, _) = live.index().lookup(rev, MAIN).unwrap().unwrap();
    assert_eq!(m.dynamic.len(), 2);
    assert_eq!(m.dynamic[0].kind, BackgroundJob);
    assert!(live.index().candidate(rev, MAIN, 0).unwrap().is_ok());
    assert_eq!(m.dynamic[1].name, None);
}
