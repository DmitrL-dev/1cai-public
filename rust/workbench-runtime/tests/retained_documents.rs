#![cfg(not(target_arch = "wasm32"))]
use base64::{engine::general_purpose::STANDARD, Engine};
use rentgen_workbench_index::{Limits, Unresolved};
use rentgen_workbench_runtime::{
    digest,
    module_identity::Binding,
    path_key,
    semantic::{
        documents::{Document, Session},
        hex, scope, Failure,
    },
    Edit, Runtime,
};
use serde_json::{json, Value};

const PROJECT: &str = "23b60a3d-2be3-4bd9-a613-44a1b66ccb51";
const OTHER: &str = "db6fd871-eef5-4777-811a-1035c04d988f";
const CALLER: &str = "Процедура Выдать()\n Склад.Остаток();\nКонецПроцедуры";
const SAVED: &str = "\u{feff}Процедура Остаток() Экспорт\r\nКонецПроцедуры";
const DIRTY: &str = "\nПроцедура Остаток()\nКонецПроцедуры";

fn identity(name: &str, text: &str) -> Binding {
    serde_json::from_value(json!({"project_id":PROJECT,"snapshot":"a".repeat(64),
  "path":format!("base/CommonModules/{name}/Ext/Module.bsl"), "sha256":hex(digest(text.as_bytes())),
  "source_format":"designer_xml","encoding":"xml","owner":null,
  "object":{"path":format!("base/CommonModules/{name}.xml"),"name":name,"kind":"CommonModule",
   "uuid":if name=="Склад" {PROJECT}else{OTHER},"sha256":"e".repeat(64)}}))
    .unwrap()
}
fn snapshot() -> Runtime {
    let mut runtime = Runtime::new(
        scope("fixture", PROJECT),
        Limits {
            modules: 2,
            facts: 24,
        },
    );
    let path = identity("Склад", SAVED).path;
    let caller = identity("Выдача", CALLER).path;
    let edits = [(&path, SAVED), (&caller, CALLER)].map(|(path, text)| Edit {
        path,
        content: Some((digest(text.as_bytes()), Some(text))),
    });
    runtime
        .apply(runtime.index().revision(), edits, || true)
        .unwrap();
    runtime
}
fn ready() -> Session {
    Session::new("fixture", PROJECT, &"a".repeat(64), snapshot()).unwrap()
}
fn saved() -> Value {
    let pin = hex(digest(SAVED.as_bytes()));
    json!({"ref":{"snapshot":{"project_id":PROJECT,"snapshot_id":"a".repeat(64),"manifest_hash":"a".repeat(64)},
    "layer_id":"base","relative_path":"CommonModules/Склад/Ext/Module.bsl","raw_sha256":pin},
  "data":STANDARD.encode(SAVED.as_bytes()),"encoding":"base64","size_bytes":SAVED.len(),"raw_sha256":pin})
}

#[test]
fn discard_requires_the_same_pin_and_bytes_and_preserves_the_callers_unsaved_lines() {
    let mut view = ready();
    let status = view.index().unwrap().revision();
    let edited = format!("\n\n{CALLER}");
    let (caller, opened) = view
        .open(
            status,
            &identity("Выдача", CALLER),
            1,
            (digest(edited.as_bytes()), &edited),
            || true,
        )
        .unwrap();
    let (provider, change) = view
        .open(
            opened.update.revision,
            &identity("Склад", SAVED),
            1,
            (digest(DIRTY.as_bytes()), DIRTY),
            || true,
        )
        .unwrap();
    let rev = change.update.revision;
    let mut invalid = Vec::new();
    for (pointer, replacement) in [
        ("/ref/snapshot/project_id", json!(OTHER)),
        ("/ref/snapshot/snapshot_id", json!("b".repeat(64))),
        ("/ref/snapshot/manifest_hash", json!("b".repeat(64))),
        ("/ref/layer_id", json!("addon")),
        (
            "/ref/relative_path",
            json!("CommonModules/склад/Ext/Module.bsl"),
        ),
        ("/ref/raw_sha256", json!("c".repeat(64))),
        ("/raw_sha256", json!("c".repeat(64))),
        ("/size_bytes", json!(SAVED.len() + 1)),
        ("/encoding", json!("utf8")),
        ("/data", json!(STANDARD.encode(vec![b'X'; SAVED.len()]))),
        ("/data", json!(STANDARD.encode(vec![0xff; SAVED.len()]))),
    ] {
        let mut bad = saved();
        *bad.pointer_mut(pointer).unwrap() = replacement;
        invalid.push(serde_json::to_vec(&bad).unwrap());
    }
    let mut bad = saved();
    bad["untested"] = json!(true);
    invalid.push(serde_json::to_vec(&bad).unwrap());
    invalid.push(
        saved()
            .to_string()
            .replacen('{', r#"{"encoding":"base64","#, 1)
            .into_bytes(),
    );
    let row = serde_json::to_vec(&saved()).unwrap();
    let key = path_key(&identity("Выдача", CALLER).path).unwrap();
    for raw in invalid {
        assert!(matches!(
            view.discard(rev, &provider, |_| Ok(raw), || true),
            Err(Failure::RefMismatch | Failure::InvalidSource)
        ));
        let (module, links) = view.index().unwrap().lookup(rev, &key).unwrap().unwrap();
        assert_eq!(module.sites[0].line, 4);
        assert_eq!(links[0], Err(Unresolved::NotExported));
    }
    let mut probes = 0;
    assert!(matches!(
        view.discard(
            rev,
            &provider,
            |_| Ok(row.clone()),
            || {
                probes += 1;
                probes < 2
            }
        ),
        Err(Failure::Cancelled)
    ));
    assert!(matches!(
        view.discard(rev, &provider, |_| Err(Failure::Busy), || true),
        Err(Failure::Busy)
    ));
    assert_eq!(view.index().unwrap().revision(), rev);
    let result = view
        .discard(
            rev,
            &provider,
            |b| {
                assert_eq!(b.path, identity("Склад", SAVED).path);
                Ok(row)
            },
            || true,
        )
        .unwrap();
    assert_eq!(result.scanned, 1);
    let (module, links) = view
        .index()
        .unwrap()
        .lookup(result.update.revision, &key)
        .unwrap()
        .unwrap();
    assert_eq!(module.sites[0].line, 4);
    assert_eq!(links[0].as_ref().unwrap().line, 1);
    assert!(matches!(
        view.discard(
            result.update.revision,
            &caller,
            |_| Err(Failure::Access),
            || true
        ),
        Err(Failure::Access)
    ));
    assert!(matches!(view.index(), Err(Failure::Access)));
}

#[test]
fn opening_another_view_or_regranting_read_never_revives_the_old_document() {
    assert!(matches!(
        Session::new("other", PROJECT, &"a".repeat(64), snapshot()),
        Err(Failure::RefMismatch)
    ));
    let binding = identity("Склад", SAVED);
    let mut view = ready();
    let first = view.index().unwrap().revision();
    let live = (digest(DIRTY.as_bytes()), DIRTY);
    for bad in [
        Binding {
            project_id: OTHER.into(),
            ..binding.clone()
        },
        Binding {
            snapshot: "b".repeat(64),
            ..binding.clone()
        },
        Binding {
            sha256: "c".repeat(64),
            ..binding.clone()
        },
    ] {
        assert!(matches!(
            view.open(first, &bad, 1, live, || true),
            Err(Failure::RefMismatch)
        ));
    }
    let (old, opened) = view.open(first, &binding, 1, live, || true).unwrap();
    let (current, updated) = view
        .change(opened.update.revision, &old, 2, live, || true)
        .unwrap();
    let rev = updated.update.revision;
    assert!(matches!(
        view.discard(
            rev,
            &old,
            |_| panic!("stale version requested bytes"),
            || true
        ),
        Err(Failure::RefMismatch)
    ));
    assert!(matches!(
        view.discard(
            first,
            &current,
            |_| panic!("stale index requested bytes"),
            || true
        ),
        Err(Failure::RefMismatch)
    ));
    assert!(matches!(
        view.discard(rev, &current, |_| Err(Failure::Access), || true),
        Err(Failure::Access)
    ));
    assert!(matches!(
        view.open(rev, &binding, 1, live, || true),
        Err(Failure::Access)
    ));
    let mut later = ready();
    let (new, again) = later.open(first, &binding, 1, live, || true).unwrap();
    let next = again.update.revision;
    assert!(matches!(
        later.discard(
            next,
            &old,
            |_| panic!("wrong session requested bytes"),
            || true
        ),
        Err(Failure::RefMismatch)
    ));
    later.retire();
    assert!(matches!(
        later.discard(
            next,
            &new,
            |_| panic!("retired session requested bytes"),
            || true
        ),
        Err(Failure::Access)
    ));
}

fn saved_pair() -> Value {
    let mut first = saved();
    let pin = hex(digest(CALLER.as_bytes()));
    first["ref"]["relative_path"] = json!("CommonModules/Выдача/Ext/Module.bsl");
    first["ref"]["raw_sha256"] = json!(pin);
    first["raw_sha256"] = json!(pin);
    first["data"] = json!(STANDARD.encode(CALLER.as_bytes()));
    first["size_bytes"] = json!(CALLER.len());
    json!({"scope":hex(scope("fixture",PROJECT)),"snapshot":"a".repeat(64),
       "total_bytes":CALLER.len()+SAVED.len(),"sources":[first,saved()]})
}

fn edited_pair() -> (Session, Document, Document) {
    let mut view = ready();
    let mut open = |name: &str, original: &str, text: &str| {
        view.open(
            view.index().unwrap().revision(),
            &identity(name, original),
            1,
            (digest(text.as_bytes()), text),
            || true,
        )
        .unwrap()
        .0
    };
    let caller = open("Выдача", CALLER, &format!("\n\n{CALLER}"));
    let provider = open("Склад", SAVED, DIRTY);
    (view, caller, provider)
}

fn check_pair(view: &Session, restored: bool) {
    let index = view.index().unwrap();
    let lookup = |name, text| path_key(&identity(name, text).path).unwrap();
    let (caller, links) = index
        .lookup(index.revision(), &lookup("Выдача", CALLER))
        .unwrap()
        .unwrap();
    let provider = index
        .lookup(index.revision(), &lookup("Склад", SAVED))
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(caller.sites[0].line, if restored { 2 } else { 4 });
    if restored {
        assert_eq!(provider.digest, digest(SAVED.as_bytes()));
        assert_eq!(links[0].as_ref().unwrap().line, 1);
    } else {
        assert_eq!(provider.digest, digest(DIRTY.as_bytes()));
        assert_eq!(links[0], Err(Unresolved::NotExported));
    }
}

#[test]
fn grouped_discard_checks_the_whole_page_before_changing_either_module() {
    let (mut view, a, b) = edited_pair();
    let rev = view.index().unwrap().revision();
    let page = saved_pair();
    let raw = page.to_string();
    let mut bad = vec![
        raw.replacen('{', r#"{"total_bytes":0,"#, 1).into_bytes(),
        raw.replacen(r#""data":"#, r#""data":"","data":"#, 1)
            .into_bytes(),
        vec![b' '; 2 * 1024 * 1024 + 1],
    ];
    let rows = &page["sources"];
    for (pointer, value) in [
        ("/scope", json!(hex(scope("another", PROJECT)))),
        ("/snapshot", json!("b".repeat(64))),
        ("/total_bytes", json!(CALLER.len() + SAVED.len() - 1)),
        ("/total_bytes", json!(CALLER.len() + SAVED.len() + 1)),
        ("/total_bytes", json!(1024 * 1024 + 1)),
        ("/sources", json!([rows[0]])),
        ("/sources", json!([rows[0], rows[1], rows[0]])),
        ("/sources", json!([rows[1], rows[0]])),
        ("/sources", json!([rows[0], rows[0]])),
        (
            "/sources/1/ref/snapshot/manifest_hash",
            json!("c".repeat(64)),
        ),
        ("/sources/1/ref/snapshot/project_id", json!(OTHER)),
        ("/sources/1/encoding", json!("text")),
        (
            "/sources/1/data",
            json!(STANDARD.encode(vec![b'X'; SAVED.len()])),
        ),
        (
            "/sources/1/data",
            json!(STANDARD.encode(vec![0xff; SAVED.len()])),
        ),
    ] {
        let mut other = page.clone();
        *other.pointer_mut(pointer).unwrap() = value;
        bad.push(other.to_string().into_bytes());
    }
    let mut extra = page.clone();
    extra["unknown"] = json!(true);
    bad.push(extra.to_string().into_bytes());
    for bytes in bad {
        let attempt = view.discard_batch(rev, &[&a, &b], |_| Ok(bytes), || true);
        assert!(matches!(
            attempt,
            Err(Failure::Limit | Failure::RefMismatch | Failure::InvalidSource)
        ));
        assert_eq!(view.index().unwrap().revision(), rev);
        check_pair(&view, false);
    }
    let mut reads = 0;
    let result = view
        .discard_batch(
            rev,
            &[&a, &b],
            |selected| {
                reads += 1;
                assert_eq!(selected.len(), 2);
                assert_eq!(selected[0].path, identity("Выдача", CALLER).path);
                assert_eq!(selected[1].path, identity("Склад", SAVED).path);
                Ok(raw.into_bytes())
            },
            || true,
        )
        .unwrap();
    assert_eq!(reads, 1);
    assert_eq!(result.scanned, 2);
    assert_eq!(result.update.revision.generation, rev.generation + 1);
    check_pair(&view, true);
    for handle in [&a, &b] {
        assert!(matches!(
            view.discard(
                result.update.revision,
                handle,
                |_| panic!("closed handle"),
                || true
            ),
            Err(Failure::RefMismatch)
        ));
    }
}

#[test]
fn grouped_discard_is_atomic_at_every_cancellation_checkpoint() {
    let (mut view, a, b) = edited_pair();
    let rev = view.index().unwrap().revision();
    let raw = serde_json::to_vec(&saved_pair()).unwrap();
    let mut stopped = 0;
    for stop in 1..=128 {
        let mut calls = 0;
        let result = view.discard_batch(
            rev,
            &[&a, &b],
            |_| Ok(raw.clone()),
            || {
                calls += 1;
                calls < stop
            },
        );
        if result.is_ok() {
            assert_eq!(calls + 1, stop);
            assert_eq!(stopped, calls);
            assert!(stopped >= 6);
            check_pair(&view, true);
            return;
        }
        assert!(matches!(result, Err(Failure::Cancelled)));
        assert_eq!(view.index().unwrap().revision(), rev);
        check_pair(&view, false);
        stopped += 1;
    }
    panic!("two modules did not complete");
}

#[test]
fn stale_and_duplicate_handles_never_trigger_a_read_and_denial_retires_both() {
    let (mut view, a, b) = edited_pair();
    let (_other, _, foreign) = edited_pair();
    let rev = view.index().unwrap().revision();
    let duplicate = a.clone();
    for group in [vec![], vec![&a, &duplicate], vec![&a; 33]] {
        assert!(matches!(
            view.discard_batch(rev, &group, |_| panic!("invalid group"), || true),
            Err(Failure::InvalidQuery)
        ));
    }
    let (next, change) = view
        .change(rev, &b, 2, (digest(DIRTY.as_bytes()), DIRTY), || true)
        .unwrap();
    let current = change.update.revision;
    for stale in [&b, &foreign] {
        assert!(matches!(
            view.discard_batch(current, &[&a, stale], |_| panic!("stale"), || true),
            Err(Failure::RefMismatch)
        ));
    }
    let group = [&a, &next];
    assert!(matches!(
        view.discard_batch(rev, &group, |_| panic!("stale index"), || true),
        Err(Failure::RefMismatch)
    ));
    assert!(matches!(
        view.discard_batch(current, &group, |_| Err(Failure::Busy), || true),
        Err(Failure::Busy)
    ));
    check_pair(&view, false);
    let live = std::cell::Cell::new(true);
    let denied = view.discard_batch(
        current,
        &group,
        |_| {
            live.set(false);
            Err(Failure::Access)
        },
        || live.get(),
    );
    assert!(matches!(denied, Err(Failure::Access)));
    assert!(matches!(view.index(), Err(Failure::Access)));
    assert!(matches!(
        view.discard_batch(current, &group, |_| panic!("retired"), || true),
        Err(Failure::Access)
    ));
}
