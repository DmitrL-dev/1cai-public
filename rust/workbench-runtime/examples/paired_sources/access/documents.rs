//! Retain one dirty module over a two-file CLI capture. The checkout is
//! detached, so each discard must obtain an exact reference from Core.
use super::{digest, fs, hex, installed, json, snapshots::Snapshots, Engine, Value, STANDARD};
use rentgen_workbench_index::{Limits, Revision};
use rentgen_workbench_runtime::{
    module_identity::Binding,
    path_key,
    semantic::{
        documents::{Document, Session},
        scope, Failure,
    },
    Edit, Runtime,
};

pub(super) struct View {
    session: Session,
    document: Document,
    revision: Revision,
}

fn read(s: &Snapshots<'_>, alternate: bool, denied: bool) -> Result<Vec<u8>, Failure> {
    let (side, reference) = if alternate {
        ("upstream", "upstream_ref")
    } else {
        ("base", "source_ref")
    };
    let alternate_path = s.root.join("preview/other-snapshot-ref.json");
    let file = if alternate {
        assert!(!alternate_path.try_exists().unwrap());
        fs::write(&alternate_path, s.header[reference].to_string()).unwrap();
        alternate_path.to_str().unwrap()
    } else {
        s.reference
    };
    let mut args = s.selected.to_vec();
    args.extend([
        "--snapshot",
        s.header[side]["snapshot"].as_str().unwrap(),
        "--semantic-module",
        s.library,
        "--semantic-sha256",
        s.sha,
        "--source-ref-json",
        file,
        "--base64",
    ]);
    let value = installed(
        s.python,
        s.root,
        "reader",
        "source-read",
        &args,
        None,
        denied.then_some("PROJECT_FORBIDDEN"),
    );
    if denied {
        assert!(value.is_null());
        return Err(Failure::Access);
    }
    assert!(value["ref"] == s.header[reference] && value["raw_sha256"] == s.header[side]["sha256"]);
    Ok(serde_json::to_vec(&value).unwrap())
}

impl View {
    pub(super) fn open(s: &Snapshots<'_>) -> Self {
        let binding: Binding = serde_json::from_value(s.header["base"].clone()).unwrap();
        let value: Value = serde_json::from_slice(&read(s, false, false).unwrap()).unwrap();
        let saved =
            String::from_utf8(STANDARD.decode(value["data"].as_str().unwrap()).unwrap()).unwrap();
        let dirty = fs::read_to_string(s.root.join("preview/current")).unwrap();
        let before = digest(saved.as_bytes());
        let after = digest(dirty.as_bytes());
        assert!(
            hex(before) == binding.sha256
                && hex(after) == s.header["draft"]["sha256"]
                && before != after
        );
        let registry = s.root.join("registry.sqlite3");
        let registry = registry.to_str().unwrap();
        let mut runtime = Runtime::new(
            scope(registry, &binding.project_id),
            Limits {
                modules: 1,
                facts: 4096,
            },
        );
        let initial = runtime
            .apply(
                runtime.index().revision(),
                [Edit {
                    path: &binding.path,
                    content: Some((before, Some(&saved))),
                }],
                || true,
            )
            .unwrap();
        let mut session =
            Session::new(registry, &binding.project_id, &binding.snapshot, runtime).unwrap();
        let (document, update) = session
            .open(
                initial.update.revision,
                &binding,
                1,
                (after, &dirty),
                || true,
            )
            .unwrap();
        assert_eq!(update.scanned, 1);
        let revision = update.update.revision;
        let index = session.index().unwrap();
        let (module, _) = index
            .lookup(revision, &path_key(&binding.path).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(module.digest, after);
        assert_eq!(module.definitions.len(), 1024);
        Self {
            session,
            document,
            revision,
        }
    }

    pub(super) fn denied(&mut self, s: &Snapshots<'_>) {
        let result = self.session.discard(
            self.revision,
            &self.document,
            |_| read(s, false, true),
            || true,
        );
        assert!(matches!(result, Err(Failure::Access)));
        assert!(matches!(self.session.index(), Err(Failure::Access)));
    }

    pub(super) fn reopen(mut self, s: &Snapshots<'_>, old: &mut Self) -> Value {
        assert_eq!(self.revision, old.revision);
        let no_read =
            |_: &Binding| -> Result<Vec<u8>, Failure> { panic!("stale handle reached the reader") };
        assert!(matches!(
            old.session
                .discard(old.revision, &old.document, no_read, || true),
            Err(Failure::Access)
        ));
        assert!(matches!(
            self.session
                .discard(self.revision, &old.document, no_read, || true),
            Err(Failure::RefMismatch)
        ));
        let wrong = self.session.discard(
            self.revision,
            &self.document,
            |_| read(s, true, false),
            || true,
        );
        assert!(matches!(wrong, Err(Failure::RefMismatch)));
        let path = path_key(s.header["base"]["path"].as_str().unwrap()).unwrap();
        let (dirty, _) = self
            .session
            .index()
            .unwrap()
            .lookup(self.revision, &path)
            .unwrap()
            .unwrap();
        let edited = hex(dirty.digest);
        assert_eq!(edited, s.header["draft"]["sha256"]);
        let restored = self
            .session
            .discard(
                self.revision,
                &self.document,
                |_| read(s, false, false),
                || true,
            )
            .unwrap();
        assert_eq!(restored.scanned, 1);
        let index = self.session.index().unwrap();
        assert!(index.lookup(self.revision, &path).is_err());
        let (saved, _) = index
            .lookup(restored.update.revision, &path)
            .unwrap()
            .unwrap();
        assert!(hex(saved.digest) == s.header["base"]["sha256"] && saved.definitions.len() == 1024);
        json!({"schema":1,"scope":"retained-document-discard","revoked":true,"retired_after_regrant":true,
        "old_document_refused":true,"other_snapshot_refused":true,
        "edited_sha256":edited,"saved_sha256":hex(saved.digest),"definitions":saved.definitions.len(),
        "scanned":restored.scanned,"stale_revision_refused":true})
    }
}
