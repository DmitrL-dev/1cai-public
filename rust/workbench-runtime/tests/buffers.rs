use rentgen_workbench_index::{Digest, Error, Limits, Unresolved};
use rentgen_workbench_runtime::{buffers::Buffers, digest, path_key, Edit, Runtime};
const CALLER: &str = "CommonModules/Receiving/Ext/Module.bsl";
const CALLEE: &str = "CommonModules/Shipping/Ext/Module.bsl";
const ORIGINAL: &str = "Процедура Проверить()\n Shipping.Принять();\nКонецПроцедуры";
const EDITED: &str = "\n\nПроцедура Проверить()\n Shipping.Принять();\nКонецПроцедуры";
const SAVED: &str = "Процедура Принять() Экспорт\nКонецПроцедуры";
const PRIVATE: &str = "Процедура Принять()\nКонецПроцедуры";
fn bytes(s: &str) -> (Digest, &str) {
    (digest(s.as_bytes()), s)
}

fn setup() -> Buffers {
    let mut runtime = Runtime::new(
        [7; 32],
        Limits {
            modules: 2,
            facts: 16,
        },
    );
    let initial = [(CALLER, ORIGINAL), (CALLEE, SAVED)].map(|(path, text)| Edit {
        path,
        content: Some((bytes(text).0, Some(text))),
    });
    runtime
        .apply(runtime.index().revision(), initial, || true)
        .unwrap();
    Buffers::new(runtime)
}

fn assert_call(session: &Buffers, text: &str, line: u32, exported: bool) {
    let index = session.index();
    let (module, targets) = index
        .lookup(index.revision(), &path_key(CALLER).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(module.digest, bytes(text).0);
    assert_eq!(module.sites.len(), 1);
    assert_eq!(module.sites[0].line, line);
    assert_eq!(targets.len(), 1);
    if exported {
        let dest = targets[0].as_ref().unwrap();
        assert_eq!(dest.module, path_key(CALLEE).unwrap());
        assert_eq!(dest.digest, bytes(SAVED).0);
        assert_eq!(dest.line, 1);
    } else {
        assert_eq!(targets[0], Err(Unresolved::NotExported));
    }
}

#[test]
fn discarding_one_module_restores_its_export_in_the_other_open_buffer() {
    let mut session = setup();
    let rev = session.index().revision();
    let (caller, opened) = session
        .open(rev, CALLER, 0, bytes(EDITED), || true)
        .unwrap();
    let (provider, hidden) = session
        .open(opened.update.revision, CALLEE, 1, bytes(PRIVATE), || true)
        .unwrap();
    assert_call(&session, EDITED, 4, false);
    let stale = hidden.update.revision;
    for (saved, ok, err) in [
        (PRIVATE, true, Error::BadDelta),
        (SAVED, false, Error::Cancelled),
    ] {
        assert!(matches!(session.close(stale,&provider,saved,||ok),Err(e) if e==err));
        assert_eq!(session.index().revision(), stale);
        assert_call(&session, EDITED, 4, false);
    }
    let restored = session.close(stale, &provider, SAVED, || true).unwrap();
    assert_eq!(restored.scanned, 1);
    assert!(matches!(
        session.index().lookup(stale, &path_key(CALLER).unwrap()),
        Err(Error::Stale)
    ));
    assert_call(&session, EDITED, 4, true);
    session
        .close(restored.update.revision, &caller, ORIGINAL, || true)
        .unwrap();
    assert_call(&session, ORIGINAL, 2, true);
}

#[test]
fn identical_paths_and_versions_do_not_reactivate_old_documents() {
    let mut a = setup();
    let mut b = setup();
    let open = |s: &mut Buffers| {
        s.open(s.index().revision(), CALLEE, 1, bytes(SAVED), || true)
            .unwrap()
    };
    let (old, batch) = open(&mut a);
    assert_eq!(batch.scanned, 0);
    let closed = a
        .close(batch.update.revision, &old, SAVED, || true)
        .unwrap();
    assert_eq!(closed.scanned, 0);
    let (new, again) = open(&mut a);
    let (foreign, _) = open(&mut b);
    let rev = again.update.revision;
    assert!(matches!(
        a.open(rev, &CALLEE.to_lowercase(), 1, bytes(PRIVATE), || true),
        Err(Error::BadDelta)
    ));
    assert!(matches!(
        a.open(rev, "unknown/Module.bsl", 1, bytes(SAVED), || true),
        Err(Error::BadDelta)
    ));
    for lost in [&old, &foreign] {
        assert!(matches!(
            a.change(rev, lost, 2, bytes(PRIVATE), || true),
            Err(Error::Stale)
        ));
        assert!(matches!(
            a.close(rev, lost, SAVED, || true),
            Err(Error::Stale)
        ));
    }
    assert!(matches!(
        a.change(rev, &new, 1, bytes(PRIVATE), || true),
        Err(Error::Stale)
    ));
    assert!(matches!(
        a.change(rev, &new, 2, (bytes(SAVED).0, PRIVATE), || true),
        Err(Error::BadDelta)
    ));
    assert!(matches!(
        a.change(rev, &new, 2, bytes(PRIVATE), || false),
        Err(Error::Cancelled)
    ));
    assert_call(&a, ORIGINAL, 2, true);
    let (last, rebound) = a.change(rev, &new, 4, bytes(PRIVATE), || true).unwrap();
    assert!(matches!(
        a.close(rev, &last, SAVED, || true),
        Err(Error::Stale)
    ));
    let current = rebound.update.revision;
    assert!(matches!(
        a.close(current, &new, SAVED, || true),
        Err(Error::Stale)
    ));
    assert!(matches!(
        a.change(current, &last, 3, bytes(SAVED), || true),
        Err(Error::Stale)
    ));
    assert_call(&a, ORIGINAL, 2, false);
    assert_call(&b, ORIGINAL, 2, true);
    a.close(current, &last, SAVED, || true).unwrap();
    assert_call(&a, ORIGINAL, 2, true);
}
