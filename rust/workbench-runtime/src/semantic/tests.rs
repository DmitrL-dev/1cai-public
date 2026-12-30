use super::*;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const MODULE: &str = "base/Catalogs/A/Forms/F/Ext/Form/Module.bsl";
const FORM: &str = "base/Catalogs/A/Forms/F/Ext/Form.xml";
const EDITED: &[u8] = b"\nProcedure Open()\nEndProcedure";
const SCOPE: Digest = [1; 32];

struct Cache(PathBuf);

impl Cache {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "rentgen-borrowed-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn image(&self) -> Vec<u8> {
        fs::read(self.0.join(format!("{}.rgs", hex(SCOPE)))).unwrap()
    }

    fn run(&self, source: &mut Borrowed) -> Result<Reply> {
        Request {
            cache: &self.0,
            scope: SCOPE,
            snapshot: digest(&[digest(source.module), digest(source.form)].concat()),
            query: Query::Handlers,
            offset: 0,
        }
        .run(source)
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

struct Borrowed {
    module: &'static [u8],
    form: &'static [u8],
    borrowed: Vec<&'static str>,
    closed: bool,
    revoke_on_close: bool,
}

impl Default for Borrowed {
    fn default() -> Self {
        Self {
            module: b"Procedure Open()\nEndProcedure",
            form: b"<Form><Events><Event>Open</Event></Events></Form>",
            borrowed: vec![],
            closed: false,
            revoke_on_close: false,
        }
    }
}

impl Capture for Borrowed {
    fn authorize(&mut self) -> Result<()> {
        if self.closed && self.revoke_on_close {
            return Err(Failure::Access);
        }
        Ok(())
    }

    fn inventory(&mut self) -> Result<Vec<Entry>> {
        Ok([
            (MODULE, self.module),
            (FORM, self.form),
            ("base/Catalogs/A.xml", b"".as_slice()),
        ]
        .into_iter()
        .map(|(path, bytes)| Entry {
            path: path.to_owned(),
            sha: digest(bytes),
            size: bytes.len(),
        })
        .collect())
    }

    fn read(&mut self, _: &Entry) -> Result<Vec<u8>> {
        panic!("the index must parse the reader's immutable bytes directly")
    }

    fn with_bytes<T: Send>(
        &mut self,
        entry: &Entry,
        inspect: impl FnOnce(&[u8]) -> Result<T> + Send,
    ) -> Result<T> {
        assert!(!self.closed);
        let (key, bytes) = match entry.path.as_str() {
            MODULE => (MODULE, self.module),
            FORM => (FORM, self.form),
            _ => panic!("unexpected source"),
        };
        self.borrowed.push(key);
        inspect(bytes)
    }

    fn finish(&mut self) -> Result<()> {
        assert!(!self.closed);
        self.closed = true;
        Ok(())
    }
}

#[test]
fn borrowed_handlers_reopen_and_reparse_only_changed_files() {
    let cache = Cache::new();
    let mut source = Borrowed::default();
    let cold = cache.run(&mut source).unwrap();
    assert_eq!((cold.scanned, cold.reused, cold.counts.linked), (2, 0, 1));
    assert_eq!(cold.rows[0]["line"], 1);
    assert_eq!(source.borrowed, [FORM, MODULE]);
    assert!(source.closed);

    let mut source = Borrowed::default();
    let warm = cache.run(&mut source).unwrap();
    assert_eq!((warm.scanned, warm.reused), (0, 2));
    assert_eq!(warm.rows, cold.rows);
    assert!(source.borrowed.is_empty() && source.closed);

    let mut source = Borrowed {
        module: EDITED,
        ..Borrowed::default()
    };
    let moved = cache.run(&mut source).unwrap();
    assert_eq!((moved.scanned, moved.reused), (1, 1));
    assert_eq!(source.borrowed, [MODULE]);
    assert_eq!(moved.rows[0]["line"], 2);

    let mut source = Borrowed {
        module: EDITED,
        form: b"<Form><Event>Absent</Event></Form>",
        ..Borrowed::default()
    };
    let changed = cache.run(&mut source).unwrap();
    assert_eq!(
        (changed.scanned, changed.reused, changed.counts.linked),
        (1, 1, 0)
    );
    assert_eq!(source.borrowed, [FORM]);
    assert_eq!(changed.rows[0]["name"], "Absent");
}

#[test]
fn text_borrows_the_original_slice_only_after_size_and_digest_match() {
    let mut source = Borrowed::default();
    let mut entry = source.inventory().unwrap().remove(0);
    let original = source.module;
    with_verified_text(&mut source, &entry, |text| {
        assert!(std::ptr::eq(text.as_bytes(), original));
        Ok(())
    })
    .unwrap();
    let reject = |source: &mut Borrowed, entry: &Entry| {
        assert_eq!(
            with_verified_text(source, entry, |_| -> Result<()> {
                panic!("unverified text")
            }),
            Err(Failure::InvalidSource)
        );
    };
    entry.size += 1;
    reject(&mut source, &entry);
    entry.size -= 1;
    entry.sha[0] ^= 1;
    reject(&mut source, &entry);
}

#[test]
fn invalid_utf8_and_revocation_do_not_replace_the_index() {
    let cache = Cache::new();
    cache.run(&mut Borrowed::default()).unwrap();
    let good = cache.image();
    for path in [MODULE, FORM] {
        let mut source = Borrowed::default();
        // The inventory describes the invalid bytes exactly, so SHA still matches.
        if path == MODULE {
            source.module = b"\xff";
        } else {
            source.form = b"\xff";
        }
        assert_eq!(cache.run(&mut source).unwrap_err(), Failure::InvalidSource);
        assert_eq!(source.borrowed, [path]);
        assert_eq!(cache.image(), good);
    }
    for changed in [true, false] {
        let mut source = Borrowed {
            revoke_on_close: true,
            ..Borrowed::default()
        };
        if changed {
            source.module = EDITED;
        }
        assert_eq!(cache.run(&mut source).unwrap_err(), Failure::Access);
        assert!(source.closed);
        assert_eq!(source.borrowed.len(), usize::from(changed));
        assert_eq!(cache.image(), good);
    }
}
