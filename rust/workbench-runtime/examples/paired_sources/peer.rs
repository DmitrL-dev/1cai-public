//! Two retained BSL modules in one editor view. The installed CLI, two
//! fresh profiles and all mutable files live in a private Linux fixture.
use super::{
    capture::{installed, Project},
    digest, fs, hex, json,
    preview_fixture::{declaration, descriptor, DECLARATION, MODULE},
    scope, Engine, Path, Value, STANDARD,
};
use rentgen_workbench_index::{Limits, Unresolved};
use rentgen_workbench_runtime::{
    module_identity::Binding,
    path_key,
    semantic::{
        documents::{Document, Session},
        Failure,
    },
    Edit, Runtime,
};

const CALL_PATH: &str = "CommonModules/Выдача/Ext/Module.bsl";
const CALL_XML: &str = "CommonModules/Выдача.xml";
const CALL: &str = "Процедура Выдать() Экспорт\n    Склад.Остаток();\nКонецПроцедуры\n";
const BASE: &str = "Процедура Остаток() Экспорт\nКонецПроцедуры\n";
const NEXT: &str = "// Изменено на диске\nПроцедура Остаток() Экспорт\nКонецПроцедуры\n";
const DRAFT: &str = "\n\nПроцедура Остаток()\nКонецПроцедуры\n";

struct Reader<'a> {
    python: &'a str,
    root: &'a Path,
    registry: &'a str,
    project: &'a str,
    library: &'a str,
    sha: &'a str,
}

impl Reader<'_> {
    fn invoke(&self, command: &str, id: &str, extra: &[&str], denial: bool) -> Value {
        let mut args = vec![
            "--registry",
            self.registry,
            "--project",
            self.project,
            "--snapshot",
            id,
            "--semantic-module",
            self.library,
            "--semantic-sha256",
            self.sha,
        ];
        args.extend_from_slice(extra);
        installed(
            self.python,
            self.root,
            "reader",
            command,
            &args,
            None,
            denial.then_some("PROJECT_FORBIDDEN"),
        )
    }

    fn reference(snapshot: &Value, path: &str, text: &str) -> Value {
        json!({"snapshot":snapshot,"layer_id":"base","relative_path":path,"raw_sha256":hex(digest(text.as_bytes()))})
    }

    /// Compare the two rows with their independently identified module pages.
    /// Feed only the actual batch bytes to the editor index.
    fn load(&self, snapshot: &Value, provider: &str, denied: bool) -> Option<View> {
        let id = snapshot["snapshot_id"].as_str().unwrap();
        let paths = [CALL_PATH, MODULE];
        let contents = [CALL, provider];
        let refs = [
            Self::reference(snapshot, CALL_PATH, CALL),
            Self::reference(snapshot, MODULE, provider),
        ];
        let result = self.invoke(
            "source-batch",
            id,
            &["--refs", &json!(refs).to_string()],
            denied,
        );
        if denied {
            assert!(result.is_null());
            return None;
        }
        let page = &result["source_batch"];
        let rows = page["sources"].as_array().unwrap();
        assert!(page["scope"] == hex(scope(self.registry, self.project)) && page["snapshot"] == id);
        assert!(rows.len() == 2 && page["total_bytes"] == CALL.len() + provider.len());

        let cache = self.root.join("cache");
        let read = |i: usize| {
            let row = &rows[i];
            let path = format!("base/{}", paths[i]);
            let module = self.invoke(
                "module-source",
                id,
                &[
                    "--path",
                    &path,
                    "--semantic-cache",
                    cache.to_str().unwrap(),
                    "--verify-inputs",
                ],
                false,
            )["module_source"]
                .take();
            let binding: Binding = serde_json::from_value(module["identity"].clone()).unwrap();
            assert!(module["source_set"]["files"] == 4 && module["source"] == *row);
            assert!(
                binding.path == path
                    && binding.snapshot == id
                    && binding.project_id == self.project
            );
            assert!(
                row["ref"] == refs[i]
                    && row["raw_sha256"] == binding.sha256
                    && row["encoding"] == "base64"
            );
            let raw = STANDARD.decode(row["data"].as_str().unwrap()).unwrap();
            assert!(raw == contents[i].as_bytes() && row["size_bytes"] == raw.len());
            (binding, String::from_utf8(raw).unwrap())
        };
        let pair = [read(0), read(1)];
        let mut runtime = Runtime::new(
            scope(self.registry, self.project),
            Limits {
                modules: 2,
                facts: 32,
            },
        );
        let edits = pair.iter().map(|(binding, text)| Edit {
            path: &binding.path,
            content: Some((digest(text.as_bytes()), Some(text.as_str()))),
        });
        let batch = runtime
            .apply(runtime.index().revision(), edits, || true)
            .unwrap();
        assert_eq!(batch.scanned, 2);
        let session = Session::new(self.registry, self.project, id, runtime).unwrap();
        Some(View {
            session,
            bindings: pair.map(|(binding, _)| binding),
        })
    }

    // This uses exactly one installed invocation and passes on the actual
    // source_batch page. Never use a retained body from View::open here.
    fn saved_group(
        &self,
        bindings: &[&Binding],
        snapshot: &Value,
        denied: bool,
    ) -> Result<Vec<u8>, Failure> {
        let id = snapshot["snapshot_id"].as_str().unwrap();
        assert_eq!(bindings.len(), 2);
        let refs: Vec<_> = bindings.iter().zip([CALL_PATH, MODULE]).map(|(binding, path)| {
            assert!(binding.path==format!("base/{path}") && binding.project_id==self.project && binding.snapshot==id);
            json!({"snapshot":snapshot,"layer_id":"base","relative_path":path,"raw_sha256":binding.sha256})
        }).collect();
        let result = self.invoke(
            "source-batch",
            id,
            &["--refs", &json!(refs).to_string()],
            denied,
        );
        if denied {
            assert!(result.is_null());
            return Err(Failure::Access);
        }
        serde_json::to_vec(&result["source_batch"]).map_err(|_| Failure::InvalidSource)
    }

    fn saved(&self, snapshot: &Value, text: &str, denied: bool) -> Result<Vec<u8>, Failure> {
        let reference = Self::reference(snapshot, MODULE, text);
        let path = self.root.join("preview/peer-ref.json");
        fs::write(&path, reference.to_string()).unwrap();
        let row = self.invoke(
            "source-read",
            snapshot["snapshot_id"].as_str().unwrap(),
            &["--source-ref-json", path.to_str().unwrap(), "--base64"],
            denied,
        );
        if denied {
            assert!(row.is_null());
            return Err(Failure::Access);
        }
        assert!(row["ref"] == reference && row["raw_sha256"] == reference["raw_sha256"]);
        Ok(serde_json::to_vec(&row).unwrap())
    }
}

struct View {
    session: Session,
    bindings: [Binding; 2],
}

impl View {
    fn open(&mut self, side: usize, text: &str) -> Document {
        let before = self.session.index().unwrap().revision();
        let (handle, batch) = self
            .session
            .open(
                before,
                &self.bindings[side],
                1,
                (digest(text.as_bytes()), text),
                || true,
            )
            .unwrap();
        assert_eq!(batch.scanned, 1);
        handle
    }

    fn check(&self, caller: &str, line: u32, provider: &str, target: Option<u32>) -> Value {
        let index = self.session.index().unwrap();
        let rev = index.revision();
        let [a, b] = self
            .bindings
            .each_ref()
            .map(|binding| path_key(&binding.path).unwrap());
        let (module, links) = index.lookup(rev, &a).unwrap().unwrap();
        let other = index.lookup(rev, &b).unwrap().unwrap().0;
        assert_eq!(module.digest, digest(caller.as_bytes()));
        assert_eq!(other.digest, digest(provider.as_bytes()));
        assert_eq!(module.sites.len(), 1);
        assert_eq!(module.sites[0].line, line);
        match (links, target) {
            ([Ok(to)], Some(expected)) => {
                assert!(to.module == b && to.digest == other.digest && to.line == expected)
            }
            ([Err(Unresolved::NotExported)], None) => {}
            _ => panic!("unexpected peer binding"),
        }
        json!({"generation":rev.generation,"caller":line,"target":target,
            "sha256":[hex(module.digest),hex(other.digest)]})
    }
}

/// A read grant is scoped to the private project. Check its durable receipt
/// on every transition, including the final return to the initial membership.
fn membership(
    project: &Project<'_>,
    root: &Path,
    reader: &Value,
    revision: u64,
    nonce: usize,
    grant: bool,
) -> Value {
    let path = root.join("preview/reader.json");
    let permission = root.join("preview/permissions.json");
    let revision_text = revision.to_string();
    let operation = format!("bbc37e79-53e8-4a35-a64d-51ca3789{nonce:04}");
    let mut args = vec![
        "--principal-json",
        path.to_str().unwrap(),
        "--operation-id",
        &operation,
        "--expected-revision",
        &revision_text,
    ];
    let change = if grant {
        args.extend(["--permissions-json", permission.to_str().unwrap()]);
        "membership-set"
    } else {
        "membership-revoke"
    };
    let row = project.invoke(change, &args);
    assert!(row == project.invoke("membership-receipt", &["--operation-id", &operation]));
    assert!(
        row["revision"] == revision + 1
            && row["operation_id"] == operation
            && row["target"] == *reader
            && row["changed"] == true
            && row["outcome"] == "committed"
    );
    assert!(row[if grant { "after" } else { "before" }] == json!(["project:read"]));
    assert!(row[if grant { "before" } else { "after" }].is_null());
    row
}

pub(super) fn run(args: Vec<String>) {
    let [python, library, pin, folder, scanner, scanner_sha]: [String; 6] =
        args.try_into().unwrap();
    assert_eq!(hex(digest(&fs::read(&library).unwrap())), pin);
    let root = Path::new(&folder);
    let caller_xml = descriptor("Выдача", "2f495c8b-8c5d-44bf-8202-3a2734597621");
    let project = Project::create(
        &python,
        root,
        &scanner,
        &scanner_sha,
        MODULE,
        &[
            (DECLARATION, declaration().as_bytes()),
            (CALL_XML, caller_xml.as_bytes()),
            (CALL_PATH, CALL.as_bytes()),
        ],
    );
    let first = project.capture(
        BASE,
        &project.initial,
        "0c0aa507-d029-4a3c-ad62-0f7525c8323b",
    );
    let a = &first["snapshot"];
    let (owner, target) = super::access::profiles(&python, root);
    fs::write(root.join("preview/reader.json"), target.to_string()).unwrap();
    fs::write(
        root.join("preview/permissions.json"),
        json!(["project:read"]).to_string(),
    )
    .unwrap();
    let original = project.invoke("membership-list", &[]);
    let start = original["revision"].as_u64().unwrap();
    assert!(
        original["memberships"].as_array().unwrap().len() == 1
            && original["memberships"][0]["principal"] == owner
    );
    let grant = |i: usize| {
        let row = membership(&project, root, &target, start + i as u64, i + 1, i % 2 == 0);
        assert!(row["actor"] == owner && row["project_id"] == a["project_id"]);
    };
    let registry = root.join("registry.sqlite3");
    let reader = Reader {
        python: &python,
        root,
        registry: registry.to_str().unwrap(),
        project: a["project_id"].as_str().unwrap(),
        library: &library,
        sha: &pin,
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .mode(0o700)
            .create(root.join("cache"))
            .unwrap();
    }
    assert!(reader.load(a, BASE, true).is_none());
    grant(0);
    let mut view = reader.load(a, BASE, false).unwrap();
    let mut observations = vec![view.check(CALL, 2, BASE, Some(1))];
    let dirty = format!("\n\n{CALL}");
    let peer = view.open(0, &dirty);
    let edited = view.open(1, DRAFT);
    observations.push(view.check(&dirty, 4, DRAFT, None));

    // Publish a different saved target while both buffers remain open.
    let second = project.capture(NEXT, &first["head"], "b9911933-7950-4d39-88f6-03b604ca682e");
    let b = &second["snapshot"];
    assert!(a["project_id"] == b["project_id"] && a["snapshot_id"] != b["snapshot_id"]);
    project.detach();
    let before = view.session.index().unwrap().revision();
    let wrong = view
        .session
        .discard(before, &edited, |_| reader.saved(b, NEXT, false), || true);
    assert!(matches!(wrong, Err(Failure::RefMismatch)));
    assert_eq!(view.session.index().unwrap().revision(), before);
    observations.push(view.check(&dirty, 4, DRAFT, None));
    let restored = view
        .session
        .discard(
            before,
            &edited,
            |binding| {
                assert_eq!(binding.path, format!("base/{MODULE}"));
                reader.saved(a, BASE, false)
            },
            || true,
        )
        .unwrap();
    assert_eq!(restored.scanned, 1);
    observations.push(view.check(&dirty, 4, BASE, Some(1)));

    let again = view.open(1, DRAFT);
    let active = view.session.index().unwrap().revision();
    grant(1);
    let blocked = view
        .session
        .discard(active, &again, |_| reader.saved(a, BASE, true), || true);
    assert!(matches!(blocked, Err(Failure::Access)));
    assert!(matches!(view.session.index(), Err(Failure::Access)));
    assert!(reader.load(a, BASE, true).is_none());
    grant(2);
    assert!(matches!(
        view.session
            .change(active, &peer, 2, (digest(CALL.as_bytes()), CALL), || true),
        Err(Failure::Access)
    ));
    // Recreate the exact same revision numbers. Old handles cannot be
    // admitted by their numbers, module keys or bytes.
    let mut fresh = reader.load(a, BASE, false).unwrap();
    let caller = fresh.open(0, &dirty);
    let changed_target = fresh.open(1, DRAFT);
    let revision = fresh.session.index().unwrap().revision();
    assert_eq!(revision, before);
    assert!(matches!(
        fresh
            .session
            .change(revision, &peer, 2, (digest(CALL.as_bytes()), CALL), || true),
        Err(Failure::RefMismatch)
    ));
    observations.push(fresh.check(&dirty, 4, DRAFT, None));
    let edited_caller = fresh
        .session
        .change(
            revision,
            &caller,
            2,
            (digest(CALL.as_bytes()), CALL),
            || true,
        )
        .unwrap();
    observations.push(fresh.check(CALL, 2, DRAFT, None));
    // Compare two edited modules as a unit. Both a valid result from the
    // wrong generation and cancellation after the read leave the pair live.
    let mut newer = reader.load(b, NEXT, false).unwrap();
    let (changed_caller, update) = fresh
        .session
        .change(
            edited_caller.1.update.revision,
            &edited_caller.0,
            3,
            (digest(dirty.as_bytes()), &dirty),
            || true,
        )
        .unwrap();
    let start_pair = update.update.revision;
    let pair = [&changed_caller, &changed_target];
    let mut group_states = vec![fresh.check(&dirty, 4, DRAFT, None)];
    let wrong_page = fresh.session.discard_batch(
        start_pair,
        &pair,
        |_| reader.saved_group(&newer.bindings.each_ref(), b, false),
        || true,
    );
    assert!(matches!(wrong_page, Err(Failure::RefMismatch)));
    group_states.push(fresh.check(&dirty, 4, DRAFT, None));

    let live = std::cell::Cell::new(true);
    let interrupted = fresh.session.discard_batch(
        start_pair,
        &pair,
        |bindings| {
            let result = reader.saved_group(bindings, a, false)?;
            live.set(false);
            Ok(result)
        },
        || live.get(),
    );
    assert!(matches!(interrupted, Err(Failure::Cancelled)));
    group_states.push(fresh.check(&dirty, 4, DRAFT, None));

    let both = fresh
        .session
        .discard_batch(
            start_pair,
            &pair,
            |bindings| reader.saved_group(bindings, a, false),
            || true,
        )
        .unwrap();
    assert_eq!(both.scanned, 2);
    assert_eq!(both.update.revision.generation, start_pair.generation + 1);
    group_states.push(fresh.check(CALL, 2, BASE, Some(1)));
    for old in pair {
        assert!(matches!(
            fresh.session.discard(
                both.update.revision,
                old,
                |_| panic!("closed peer"),
                || true
            ),
            Err(Failure::RefMismatch)
        ));
    }
    fresh.session.retire();
    observations.push(newer.check(CALL, 2, NEXT, Some(2)));
    let pending = [newer.open(0, &dirty), newer.open(1, DRAFT)];
    let selected = newer.session.index().unwrap().revision();
    group_states.push(newer.check(&dirty, 4, DRAFT, None));
    grant(3);
    let revoked = newer.session.discard_batch(
        selected,
        &pending.each_ref(),
        |bindings| reader.saved_group(bindings, b, true),
        || true,
    );
    assert!(matches!(revoked, Err(Failure::Access)));
    assert!(matches!(newer.session.index(), Err(Failure::Access)));
    assert!(reader.load(b, NEXT, true).is_none());
    let final_members = project.invoke("membership-list", &[]);
    assert!(
        original["memberships"] == final_members["memberships"]
            && final_members["revision"] == start + 4
    );
    assert!(project.invoke("project-head", &[]) == second["head"]);
    assert_eq!(hex(digest(&fs::read(&library).unwrap())), pin);
    println!(
        "{}",
        json!({"schema":2,"scope":"installed-linux-editor-peers","snapshots":[a["snapshot_id"],b["snapshot_id"]],
        "discard_batch":{"states":group_states,"outcomes":["other_snapshot","cancelled","restored","access_revoked"],
            "scanned":both.scanned,"closed":pair.len(),"retired_on_denial":true},
        "module_sha256":pin,"scanner_sha256":scanner_sha,"states":observations,"grants":[start,start+4],
        "other_snapshot_refused":true,"restored_scans":restored.scanned,"reader_retired":true,
        "old_peer_refused":true,"batch_denials":["initial","revoked","final"],"source_detached":true,
        "head_unchanged_after_detach":true,"final_access":false,"native_session":false})
    );
}
