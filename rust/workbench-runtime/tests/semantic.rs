use rentgen_workbench_runtime::{digest, semantic::*};
#[path = "semantic/compile.rs"]
mod compile;
#[path = "semantic/frames.rs"]
mod frames;
#[path = "semantic/layers.rs"]
mod layer_transfers;
#[path = "semantic/unlinked.rs"]
mod unlinked;
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

#[test]
fn inventory_hash_text_accepts_only_exact_lowercase_hex() {
    let digest = std::array::from_fn(|i| (i * 8 + 7) as u8);
    let encoded = hex(digest);
    assert_eq!(hash(&encoded), Ok(digest));
    for pos in 0..64 {
        for byte in 0..=127u8 {
            let mut raw = encoded.as_bytes().to_owned();
            raw[pos] = byte;
            let candidate = std::str::from_utf8(&raw).unwrap();
            if matches!(byte, b'0'..=b'9' | b'a'..=b'f') {
                assert_eq!(validate_hash(candidate), Ok(()));
                assert_eq!(hex(hash(candidate).unwrap()), candidate);
            } else {
                assert_eq!(validate_hash(candidate), Err(Failure::InvalidSource));
                assert_eq!(hash(candidate), Err(Failure::InvalidSource));
            }
        }
    }
    for bad in ["a".repeat(63), "a".repeat(65), "я".repeat(32)] {
        assert_eq!(validate_hash(&bad), Err(Failure::InvalidSource));
        assert_eq!(hash(&bad), Err(Failure::InvalidSource));
    }
}

static NEXT: AtomicUsize = AtomicUsize::new(1);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "rentgen-semantic-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn request<'a>(&'a self, query: Query<'a>) -> Request<'a> {
        Request {
            scope: [1; 32],
            snapshot: [2; 32],
            cache: &self.0,
            query,
            offset: 0,
        }
    }
    fn image(&self) -> PathBuf {
        self.0.join(format!("{}.rgs", hex([1; 32])))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
#[derive(Default)]
struct Source {
    files: BTreeMap<String, String>,
    checks: usize,
    reverse: bool,
    refuse: usize,
    reads: usize,
    offline: bool,
    bad: bool,
    cancel: bool,
    corrupt_path: Option<String>,
    read_log: Vec<String>,
    exit_error: bool,
    closed: usize,
    budget: Option<usize>,
}
impl Capture for Source {
    fn page_bytes(&self) -> usize {
        self.budget.unwrap_or(1024 * 1024)
    }
    fn authorize(&mut self) -> Result<()> {
        self.checks += 1;
        if self.checks == self.refuse {
            Err(Failure::Access)
        } else {
            Ok(())
        }
    }
    fn inventory(&mut self) -> Result<Vec<Entry>> {
        let mut entries: Vec<_> = self
            .files
            .iter()
            .map(|(p, s)| Entry {
                path: p.clone(),
                size: s.len(),
                sha: digest(s.as_bytes()),
            })
            .collect();
        if self.reverse {
            entries.reverse();
        }
        Ok(entries)
    }
    fn read(&mut self, e: &Entry) -> Result<Vec<u8>> {
        assert!(!self.offline, "unexpected source read");
        self.reads += 1;
        self.read_log.push(e.path.clone());
        let mut b = self.files[&e.path].as_bytes().to_vec();
        if self.bad || self.corrupt_path.as_deref() == Some(e.path.as_str()) {
            b[0] ^= 1;
        }
        Ok(b)
    }
    fn active(&self) -> bool {
        !(self.cancel && self.reads > 0)
    }
    fn finish(&mut self) -> Result<()> {
        self.closed += 1;
        if self.exit_error {
            return Err(Failure::Access);
        }
        Ok(())
    }
}
#[test]
fn common_template_is_a_fresh_declaration_of_the_exact_format_and_name() {
    const ID: &str = "10000000-0000-4000-8000-000000000009";
    let xml = format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><CommonTemplate uuid="{ID}"><Properties><Name>Layout</Name></Properties></CommonTemplate></MetaDataObject>"#
    );
    let mdo = include_str!(
        "../../../packaging/fixtures/edt-inventory-v1/base/CommonTemplates/Layout/Layout.mdo"
    );
    for (file, format, text) in [
        ("Layout.xml", "designer_xml", xml.as_str()),
        ("Layout/Layout.mdo", "edt", mdo),
    ] {
        let path = format!("base/CommonTemplates/{file}");
        let mut source = Source::default();
        source.files.insert(path.clone(), text.to_owned());
        let entry = source.inventory().unwrap().pop().unwrap();
        let read = |source: &mut Source, kind, label| {
            identity::common_template_uuid(source, &entry, kind, label)
        };
        assert_eq!(read(&mut source, format, "Layout").unwrap(), ID);
        assert_eq!(source.read_log, [path.clone()]);
        for (kind, name) in [("unknown", "Layout"), (format, "Other")] {
            assert_eq!(read(&mut source, kind, name), Err(Failure::RefMismatch));
        }
        assert_eq!(source.reads, 1);
        source.bad = true;
        assert_eq!(
            read(&mut source, format, "Layout"),
            Err(Failure::InvalidSource)
        );
        source.bad = false;
        source.refuse = source.checks + 2;
        assert_eq!(read(&mut source, format, "Layout"), Err(Failure::Access));
        source.cancel = true;
        assert_eq!(read(&mut source, format, "Layout"), Err(Failure::Cancelled));
        source.cancel = false;
        for altered in [
            text.replace("Layout", "Other"),
            text.replace("CommonTemplate", "CommonModule"),
            text.replace(ID, "bad"),
            text.replace("http://", "urn:unknown:"),
        ] {
            source.files.insert(path.clone(), altered);
            let changed = source.inventory().unwrap().pop().unwrap();
            assert_eq!(
                identity::common_template_uuid(&mut source, &changed, format, "Layout"),
                Err(Failure::InvalidSource)
            );
        }
    }
}

const API: &str = "base/CommonModules/Api/Ext/Module.bsl";
const MAIN: &str = "base/a.bsl";
const PRIVATE: &str = "private comment must not be retained";
fn source_ref(src: &Source, path: &str) -> serde_json::Value {
    let (layer, relative) = path.split_once('/').unwrap();
    serde_json::json!({"snapshot":{"project_id":"p","snapshot_id":hex([2;32]),"manifest_hash":hex([2;32])},
        "layer_id":layer,"relative_path":relative,"raw_sha256":hex(digest(src.files[path].as_bytes()))})
}
fn batch(src: &mut Source, refs: &serde_json::Value) -> Result<serde_json::Value> {
    read_batch(
        src,
        "reg",
        "p",
        &hex([2; 32]),
        &refs.to_string(),
        BatchOutput::Page,
    )
    .map(|v| serde_json::from_slice(&v).unwrap())
}
#[test]
fn retention_hint_obeys_the_same_frame_and_count_bounds_as_the_batch() {
    let src = sources();
    let first = source_ref(&src, MAIN);
    let mut other = first.clone();
    other["layer_id"] = serde_json::json!("ext");
    assert_eq!(
        batch_paths(&serde_json::json!([&first, other]).to_string()).unwrap(),
        [
            ("base".to_owned(), "a.bsl".to_owned()),
            ("ext".to_owned(), "a.bsl".to_owned())
        ]
    );
    assert_eq!(batch_paths("[]"), Err(Failure::InvalidQuery));
    assert_eq!(batch_paths(&" ".repeat(65537)), Err(Failure::Limit));
    for n in [32, 33] {
        let request = serde_json::to_string(&vec![&first; n]).unwrap();
        assert_eq!(batch_paths(&request).is_ok(), n == 32);
    }
}

#[test]
fn exact_sources_preserve_order_and_authorize_only_complete_results() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut src = sources();
    let refs = serde_json::json!([source_ref(&src, MAIN), source_ref(&src, API)]);
    let out = batch(&mut src, &refs).unwrap();
    assert_eq!((src.reads, src.closed, src.checks), (2, 1, 2));
    assert_eq!(out["scope"], hex(scope("reg", "p")));
    let id = "00000000-0000-4000-8000-000000000001";
    let wire = read_batch(
        &mut src,
        "reg",
        "p",
        &hex([2; 32]),
        &refs.to_string(),
        BatchOutput::Cli(id),
    )
    .unwrap();
    assert_eq!(wire.iter().filter(|b| **b == b'\n').count(), 1);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&wire).unwrap(),
        serde_json::json!({"result":{"source_batch":out},"request_id":id})
    );
    assert_eq!(
        out["total_bytes"],
        src.files[MAIN].len() + src.files[API].len()
    );
    for (i, p) in [MAIN, API].iter().enumerate() {
        let row = &out["sources"][i];
        assert_eq!(row["ref"], refs[i]);
        assert_eq!(row["data"], STANDARD.encode(&src.files[*p]));
    }
    for (src, why) in [
        (
            Source {
                bad: true,
                ..sources()
            },
            Failure::InvalidSource,
        ),
        (
            Source {
                exit_error: true,
                ..sources()
            },
            Failure::Access,
        ),
        (
            Source {
                refuse: 2,
                ..sources()
            },
            Failure::Access,
        ),
        (
            Source {
                cancel: true,
                ..sources()
            },
            Failure::Cancelled,
        ),
    ] {
        let mut src = src;
        assert_eq!(batch(&mut src, &refs), Err(why));
    }
}
#[test]
fn batch_borrows_verified_bytes_and_streams_standard_base64_at_transport_limits() {
    use base64::{engine::general_purpose::STANDARD, Engine};

    struct Borrowed {
        bytes: Vec<u8>,
        duplicate_peer: bool,
        reads: usize,
    }
    impl Capture for Borrowed {
        fn authorize(&mut self) -> Result<()> {
            Ok(())
        }
        fn inventory(&mut self) -> Result<Vec<Entry>> {
            let mut entries = vec![Entry {
                path: MAIN.into(),
                sha: digest(&self.bytes),
                size: self.bytes.len(),
            }];
            if self.duplicate_peer {
                let peer = Entry {
                    path: API.into(),
                    sha: digest(&[]),
                    size: 0,
                };
                entries.extend([peer.clone(), peer]);
            }
            Ok(entries)
        }
        fn read(&mut self, _: &Entry) -> Result<Vec<u8>> {
            panic!("the transport should not need to copy the source")
        }
        fn with_bytes<T: Send>(
            &mut self,
            entry: &Entry,
            inspect: impl FnOnce(&[u8]) -> Result<T> + Send,
        ) -> Result<T> {
            assert_eq!(entry.path, MAIN);
            self.reads += 1;
            inspect(&self.bytes)
        }
    }
    let snapshot = hex([2; 32]);
    let mut reference = source_ref(&sources(), MAIN);
    for size in [
        0,
        1,
        2,
        3,
        767,
        768,
        769,
        640 * 1024,
        640 * 1024 + 1,
        1024 * 1024,
    ] {
        let mut source = Borrowed {
            bytes: (0..size).map(|i| i as u8).collect(),
            duplicate_peer: true,
            reads: 0,
        };
        reference["raw_sha256"] = hex(digest(&source.bytes)).into();
        let refs = serde_json::json!([reference]).to_string();
        let run = |s: &mut Borrowed, out| read_batch(s, "reg", "p", &snapshot, &refs, out);
        assert_eq!(
            run(&mut source, BatchOutput::Page),
            Err(Failure::InvalidSource)
        );
        assert_eq!(source.reads, 0);
        source.duplicate_peer = false;
        let page = run(&mut source, BatchOutput::Page).unwrap();
        assert_eq!(source.reads, 1);
        let value: serde_json::Value = serde_json::from_slice(&page).unwrap();
        let row = &value["sources"][0];
        assert_eq!(row["ref"], reference);
        assert_eq!(row["size_bytes"], size);
        assert_eq!(row["data"], STANDARD.encode(&source.bytes));
        let mcp = run(&mut source, BatchOutput::Mcp);
        if size <= 640 * 1024 {
            assert_eq!(mcp.unwrap(), page);
            assert_eq!(source.reads, 2);
        } else {
            assert_eq!(mcp, Err(Failure::Limit));
            assert_eq!(source.reads, 1);
        }
    }
}

#[test]
fn exact_sources_preflight_the_last_ref_and_total_before_first_read() {
    use serde_json::json;
    let mut src = sources();
    let main = source_ref(&src, MAIN);
    let api = source_ref(&src, API);
    for (pointer, value, why) in [
        ("/snapshot/snapshot_id", hex([1; 32]), Failure::RefMismatch),
        (
            "/snapshot/manifest_hash",
            hex([3; 32]),
            Failure::RefMismatch,
        ),
        (
            "/snapshot/project_id",
            "another".to_owned(),
            Failure::RefMismatch,
        ),
        ("/raw_sha256", hex([4; 32]), Failure::RefMismatch),
        (
            "/relative_path",
            "a.BSL".to_owned(),
            Failure::SourceNotFound,
        ),
        ("/layer_id", "base/x".to_owned(), Failure::InvalidQuery),
        (
            "/relative_path",
            "../file".to_owned(),
            Failure::InvalidQuery,
        ),
    ] {
        let mut wrong = api.clone();
        *wrong.pointer_mut(pointer).unwrap() = json!(value);
        assert_eq!(batch(&mut src, &json!([main, wrong])), Err(why));
    }
    for bad in [json!([]), json!([main, main]), json!(vec![api; 33])] {
        assert_eq!(batch(&mut src, &bad), Err(Failure::InvalidQuery));
    }
    src.files.insert(API.into(), "x".repeat(1024 * 1024));
    let large = source_ref(&src, API);
    assert_eq!(batch(&mut src, &json!([main, large])), Err(Failure::Limit));
    assert_eq!(
        read_batch(
            &mut src,
            "reg",
            "p",
            &hex([2; 32]),
            &json!([large]).to_string(),
            BatchOutput::Mcp
        ),
        Err(Failure::Limit)
    );
    assert_eq!(src.reads, 0);
    assert_eq!(
        batch(&mut src, &json!([large])).unwrap()["total_bytes"],
        1024 * 1024
    );
}
fn sources() -> Source {
    let mut src = Source::default();
    src.files.insert(
        API.into(),
        format!("// {PRIVATE}\nProcedure Work() Export\nEndProcedure"),
    );
    src.files.insert(
        MAIN.into(),
        r#"Procedure Start()
Api.Work(); Выполнить("Api.Work()"); Вычислить(Имя); Массив[0].Run();
Start(); A.B.C(); New NotifyDescription("Result",ThisObject);
EndProcedure
Procedure Result() Export
EndProcedure
Procedure Dup()
EndProcedure
Procedure DUP()
EndProcedure"#
            .into(),
    );
    src
}

fn literal<'a>(dir: &'a Temp, name: &'a str) -> text::Request<'a> {
    text::Request {
        scope: [1; 32],
        snapshot: [2; 32],
        cache: &dir.0,
        name,
        offset: 0,
    }
}
#[test]
fn literal_membership_never_rejects_overlaps_or_unaligned_unicode() {
    let dir = Temp::new();
    let mut src = Source::default();
    let alphabet = "ЁёЙЇѿя東京🌏1e\u{301}b/😀";
    for i in 0..10 {
        src.files.insert(
            format!("base/{i}.bsl"),
            format!("{}{}{}", "-".repeat(i), alphabet, "+".repeat(12 - i)),
        );
    }
    literal(&dir, "absent").run(&mut src).unwrap();
    let scalars: Vec<_> = alphabet.chars().collect();
    for n in 0..scalars.len() {
        for end in (n + 1)..=scalars.len() {
            let query = scalars[n..end].iter().collect::<String>();
            let result = literal(&dir, &query).run(&mut src).unwrap();
            assert_eq!((result.total_matches, result.reused), (10, 10));
        }
    }
}
#[test]
fn literal_index_excludes_only_impossible_files_and_keeps_no_source_text() {
    let dir = Temp::new();
    let mut src = sources();
    src.files
        .insert("addon/a.bsl".into(), format!("// {PRIVATE}"));
    src.files.insert("base/script.os".into(), "// Код".into());
    src.files.insert("base/script.bsp".into(), "// Код".into());
    src.files.insert("base/doc.xml".into(), PRIVATE.into());
    let req = literal(&dir, PRIVATE);
    let expected = req.full_scan(&mut src).unwrap();
    assert_eq!((expected.total_matches, expected.read_modules), (2, 5));
    let cold = req.run(&mut src).unwrap();
    assert_eq!((cold.scanned, cold.reused, cold.read_modules), (5, 0, 5));
    let warm = req.run(&mut src).unwrap();
    assert_eq!((warm.scanned, warm.reused, warm.read_modules), (0, 5, 2));
    for page in [&cold, &warm] {
        assert_eq!(page.rows, expected.rows);
        assert_eq!(page.rows[0]["path"], "addon/a.bsl");
        assert_eq!(page.rows[0]["kind"], "text");
        assert_eq!(page.rows[0]["column"], 4);
        assert_eq!(page.rows[0]["length"], PRIVATE.chars().count());
        assert!(!serde_json::to_string(page).unwrap().contains(PRIVATE));
    }
    let cache = dir
        .0
        .join(format!("{}.rgs", hex(text::storage_scope(req.scope))));
    let image = fs::read(&cache).unwrap();
    assert!(!image
        .windows(PRIVATE.len())
        .any(|w| w == PRIVATE.as_bytes()));
    assert_eq!(literal(&dir, "Код").run(&mut src).unwrap().total_matches, 2);
    for term in [
        "A",
        "()",
        "ми",
        "Массив",
        "Work",
        "Api.Work()",
        "\"Api.",
        "private",
        "not found",
    ] {
        let q = literal(&dir, term);
        assert_eq!(
            q.run(&mut src).unwrap().rows,
            q.full_scan(&mut src).unwrap().rows
        );
    }
    src.offline = true;
    assert_eq!(
        literal(&dir, "ImpossibleQueryLongName0123")
            .run(&mut src)
            .unwrap()
            .read_modules,
        0
    );
    src.offline = false;
    let mut req = req;
    req.snapshot = [4; 32];
    src.files.remove("addon/a.bsl");
    src.files.insert(API.into(), "// changed".into());
    src.files.insert(MAIN.into(), format!("\r\n// {PRIVATE}"));
    let next = req.run(&mut src).unwrap();
    assert_eq!((next.scanned, next.reused, next.total_matches), (2, 2, 1));
    assert_eq!(next.rows[0]["path"], MAIN);
    assert_eq!(next.rows[0]["line"], 2);
    fs::write(&cache, b"truncated").unwrap();
    let rebuilt = req.run(&mut src).unwrap();
    assert_eq!(rebuilt.rows, next.rows);
    assert_eq!(rebuilt.scanned, 4);
}
#[test]
fn subsequent_literal_pages_read_only_their_modules_and_recheck_the_bytes() {
    let dir = Temp::new();
    let mut src = Source::default();
    let word = "Совпадение_0123456";
    for n in 0..12 {
        src.files.insert(
            format!("base/{n:02}.bsl"),
            format!("\u{feff}{}", format!("// {word}\r\n").repeat(50)),
        );
    }
    let mut req = literal(&dir, word);
    let first = req.run(&mut src).unwrap();
    assert_eq!(
        (first.total_matches, first.next_offset, first.read_modules),
        (600, Some(200), 12)
    );
    req.offset = 200;
    let expected = req.full_scan(&mut src).unwrap();
    let second = req.run(&mut src).unwrap();
    assert_eq!(second.rows, expected.rows);
    assert_eq!(
        (
            second.read_modules,
            second.total_matches,
            second.next_offset
        ),
        (4, 600, Some(400))
    );
    assert_eq!((second.scanned, second.reused), (0, 12));
    src.bad = true;
    assert!(matches!(req.run(&mut src), Err(Failure::InvalidSource)));
    src.bad = false;
    req.offset = 201;
    let middle = req.run(&mut src).unwrap();
    assert_eq!(middle.read_modules, 5);
    assert_eq!(middle.rows, req.full_scan(&mut src).unwrap().rows);
    src.budget = Some(320);
    let narrow = req.run(&mut src).unwrap();
    let expected = req.full_scan(&mut src).unwrap();
    assert_eq!(
        (narrow.rows, narrow.next_offset),
        (expected.rows, expected.next_offset)
    );
    src.budget = None;
    req.offset = 400;
    let last = req.run(&mut src).unwrap();
    assert_eq!(
        (last.read_modules, last.next_offset, last.total_matches),
        (4, None, 600)
    );
    req.offset = 600;
    let empty = req.run(&mut src).unwrap();
    assert!(empty.rows.is_empty() && empty.next_offset.is_none());
    req.offset = 601;
    assert!(matches!(req.run(&mut src), Err(Failure::InvalidQuery)));
    req.offset = 200;
    src.refuse = src.checks + 2;
    assert!(matches!(req.run(&mut src), Err(Failure::Access)));
    src.refuse = 0;
    src.reads = 0;
    src.cancel = true;
    assert!(matches!(req.run(&mut src), Err(Failure::Cancelled)));
    src.cancel = false;
    src.exit_error = true;
    assert!(matches!(req.run(&mut src), Err(Failure::Access)));
}

#[test]
fn page_counts_are_disposable_and_bound_to_query_snapshot_and_complete_inventory() {
    let dir = Temp::new();
    let mut src = Source::default();
    let text = "секретный_фрагмент_01234567";
    src.files
        .insert(MAIN.into(), format!("{text}\n").repeat(202));
    src.files.insert(API.into(), "Другое".repeat(231));
    let mut req = literal(&dir, text);
    req.run(&mut src).unwrap();
    let counts = dir
        .0
        .join(format!("{}.rgs", hex(text::counts_scope(req.scope))));
    let saved = fs::read(&counts).unwrap();
    assert!(saved.len() < 1024);
    assert!(!saved.windows(text.len()).any(|w| w == text.as_bytes()));
    assert!(!saved.windows(32).any(|w| w == digest(text.as_bytes())));
    req.offset = 200;
    for corrupt in [vec![], b"truncated".to_vec(), vec![1; 150000]] {
        fs::write(&counts, corrupt).unwrap();
        assert_eq!(
            req.run(&mut src).unwrap().rows,
            req.full_scan(&mut src).unwrap().rows
        );
    }
    fs::write(&counts, &saved).unwrap();
    req.name = "Другое";
    assert_eq!(req.run(&mut src).unwrap().total_matches, 231);
    req.name = text;
    req.snapshot = [71; 32];
    assert_eq!(req.run(&mut src).unwrap().total_matches, 202);
    assert_ne!(fs::read(&counts).unwrap(), saved);
    src.files.insert(API.into(), format!("{text}\n").repeat(7));
    let changed = req.run(&mut src).unwrap();
    assert_eq!(changed.total_matches, 209);
    assert_eq!(changed.rows, req.full_scan(&mut src).unwrap().rows);
    src.files.remove(MAIN);
    assert!(matches!(req.run(&mut src), Err(Failure::InvalidQuery)));
}

#[test]
fn literal_limits_paging_cancellation_and_permissions_apply_to_warm_and_cold() {
    let dir = Temp::new();
    let mut src = Source::default();
    src.files
        .insert(MAIN.into(), format!("\u{feff}{}", "я".repeat(205)));
    let mut req = literal(&dir, "яя");
    for term in ["", " ", "\n", "abc\r", "bad\0text", &"я".repeat(129)] {
        assert!(matches!(
            literal(&dir, term).run(&mut src),
            Err(Failure::InvalidQuery)
        ));
    }
    assert_eq!(src.reads, 0);
    let cold = req.run(&mut src).unwrap();
    assert_eq!(cold.next_offset, Some(200));
    assert_eq!(cold.rows[199]["column"], 200);
    req.offset = 200;
    let tail = req.run(&mut src).unwrap();
    assert_eq!(tail.rows.len(), 4);
    assert_eq!(tail.rows[3]["column"], 204);
    assert_eq!(tail.next_offset, None);
    req.offset = 205;
    assert!(matches!(req.run(&mut src), Err(Failure::InvalidQuery)));
    req.offset = 0;
    src.budget = Some(1);
    assert!(matches!(req.run(&mut src), Err(Failure::Limit)));
    src.budget = None;
    src.refuse = src.checks + 2;
    assert!(matches!(req.run(&mut src), Err(Failure::Access)));
    src.refuse = 0;
    let cache = dir
        .0
        .join(format!("{}.rgs", hex(text::storage_scope(req.scope))));
    let image = fs::read(&cache).unwrap();
    src.files.insert(MAIN.into(), "яя".into());
    src.bad = true;
    assert!(matches!(req.run(&mut src), Err(Failure::InvalidSource)));
    src.bad = false;
    src.exit_error = true;
    assert!(matches!(req.run(&mut src), Err(Failure::Access)));
    src.exit_error = false;
    src.cancel = true;
    src.reads = 0;
    assert!(matches!(req.run(&mut src), Err(Failure::Cancelled)));
    src.cancel = false;
    src.refuse = src.checks + 2;
    assert!(matches!(req.run(&mut src), Err(Failure::Access)));
    assert_eq!(fs::read(&cache).unwrap(), image);
}

fn designer(owner: &str, uuid: &str) -> String {
    format!(
        r#"<MetaDataObject><Document uuid="{uuid}"><Properties><Name>{owner}</Name></Properties>
      <ChildObjects><Attribute><Properties><Name>DueDate</Name><Synonym><item><lang>ru</lang>
      <content>Срок поставки</content></item><item><lang>en</lang><content>Delivery date</content>
      </item></Synonym></Properties></Attribute></ChildObjects>
      </Document></MetaDataObject>"#
    )
}
const DOC: &str = "base/Documents/Order.xml";
#[test]
fn saved_edt_metadata_describes_the_same_form_as_inventory_v2() {
    // The existing EDT fixture has no BSL. Attach a test module without
    // changing the descriptor, owner or implementation form.
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packaging/fixtures/edt-metadata-v1/created");
    let dir = Temp::new();
    let layers = [("base".into(), "edt".into())];
    let mut request = identity_request(&dir, &layers);
    request.path = "base/Catalogs/Products/Forms/ItemForm/Ext/Form/Module.bsl";
    let mut src = Source::default();
    for name in [
        "Configuration.xml",
        "Languages/Russian.xml",
        "Catalogs/Products.xml",
        "Catalogs/Products/Forms/ItemForm.xml",
        "Catalogs/Products/Forms/ItemForm/Ext/Form.xml",
    ] {
        src.files.insert(
            format!("base/{name}"),
            fs::read_to_string(base.join(name)).unwrap(),
        );
    }
    src.files
        .insert(request.path.into(), "// controlled module\n".into());
    let page = request.run(&mut src).unwrap();
    assert_eq!((page.scanned, page.identities), (4, 5));
    assert_eq!(
        page.identity.object.uuid,
        "44821c5c-7eaf-4b40-ba04-dc79e0c71268"
    );
    assert_eq!(
        page.identity.owner.unwrap().uuid,
        "fb28b18e-d2a3-4f48-8390-c0d609c9e7c0"
    );
}
const ITEM: &str = "base/Documents/Order/Forms/Item.xml";
const FORM_MODULE: &str = "base/Documents/Order/Forms/Item/Ext/Form/Module.bsl";
const ITEM_ID: &str = "adc52bb8-354f-427a-9de7-0e6dc8114a01";
const DOCUMENT_ID: &str = "6d493a08-e8f2-4c4b-a94b-0e5ef9e61331";

fn identity_sources() -> Source {
    let mut src = Source::default();
    let xml = |kind: &str, name: &str, id: &str, children: &str| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><{kind} uuid="{id}"><Properties><Name>{name}</Name></Properties><ChildObjects>{children}</ChildObjects></{kind}></MetaDataObject>"#
        )
    };
    src.files.insert(
        DOC.into(),
        xml("Document", "Order", DOCUMENT_ID, "<Form>Item</Form>"),
    );
    src.files
        .insert(ITEM.into(), xml("Form", "Item", ITEM_ID, ""));
    src.files.insert(FORM_MODULE.into(), "// форма\r\n".into());
    src.files.insert(
        "base/CommonModules/Api.xml".into(),
        xml(
            "CommonModule",
            "Api",
            "9c0642aa-3bb0-48f0-81f2-362bab9205a1",
            "",
        ),
    );
    src.files.insert(API.into(), "// API".into());
    // The very same UUID in another layer must not participate.
    src.files.insert(ADDON.into(), src.files[DOC].clone());
    src
}

fn identity_request<'a>(dir: &'a Temp, layers: &'a [(String, String)]) -> identity::Request<'a> {
    identity::Request {
        project: "11111111-1111-4111-8111-111111111111",
        scope: [2; 32],
        snapshot: [3; 32],
        cache: &dir.0,
        layers,
        path: FORM_MODULE,
    }
}

#[test]
fn verify_inputs_reads_every_retained_byte_once_without_using_or_replacing_the_index() {
    let dir = Temp::new();
    let layers = [
        ("base".into(), "designer_xml".into()),
        ("addon".into(), "designer_xml".into()),
    ];
    let request = identity_request(&dir, &layers);
    let mut src = identity_sources();
    src.files
        .insert("addon/Forms/Empty.form".into(), String::new());
    src.files
        .insert("addon/Прочее/Ext/Module.bsl".into(), PRIVATE.into());
    let light = serde_json::to_value(request.run(&mut src).unwrap()).unwrap();
    assert!(light.get("verification").is_none());
    let image = fs::read_dir(&dir.0)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|s| s == "rgs"))
        .unwrap();
    let old = fs::read(&image).unwrap();
    for reverse in [true, false] {
        src.reverse = reverse;
        src.read_log.clear();
        let prior = src.closed;
        let proof = serde_json::to_value(request.verify_inputs(&mut src).unwrap()).unwrap();
        assert_eq!(src.closed, prior + 1);
        src.read_log.sort();
        assert_eq!(src.read_log, src.files.keys().cloned().collect::<Vec<_>>());
        for key in [
            "identity",
            "module_input_id",
            "source_set",
            "scanned",
            "scope",
            "snapshot",
        ] {
            assert_eq!(proof[key], light[key]);
        }
        assert_eq!(proof["reused"], 0);
        assert!(!proof.to_string().contains(PRIVATE));
        let observed = &proof["verification"];
        assert_eq!(observed["schema"], 1);
        assert_eq!(observed["scope"], "verified-retained-sources-v1");
        assert_eq!(
            observed["source_set_id"],
            light["source_set"]["source_set_id"]
        );
        assert_eq!(observed["files"], src.files.len());
        assert_eq!(
            observed["bytes"],
            src.files.values().map(String::len).sum::<usize>()
        );
        assert_eq!(observed["module_bytes"], src.files[FORM_MODULE].len());
        assert_eq!(observed["write_allowed"], false);
        assert_eq!(observed["live_verified"], false);
        assert_eq!(fs::read(&image).unwrap(), old);
    }
}

#[test]
fn verify_inputs_refuses_unselected_damage_cancellation_and_late_revocation() {
    let dir = Temp::new();
    let layers = [
        ("base".into(), "designer_xml".into()),
        ("addon".into(), "designer_xml".into()),
    ];
    let req = identity_request(&dir, &layers);
    for file in identity_sources().files.into_keys() {
        let mut src = identity_sources();
        src.corrupt_path = Some(file.clone());
        assert_eq!(
            req.verify_inputs(&mut src).unwrap_err(),
            Failure::InvalidSource,
            "{file}"
        );
        assert!(src.read_log.contains(&file));
    }
    let mut denied = identity_sources();
    denied.refuse = 1;
    assert_eq!(req.verify_inputs(&mut denied).unwrap_err(), Failure::Access);
    assert_eq!(denied.reads, 0);
    let mut cancelled = identity_sources();
    cancelled.cancel = true;
    assert_eq!(
        req.verify_inputs(&mut cancelled).unwrap_err(),
        Failure::Cancelled
    );
    assert_eq!(cancelled.reads, 1);
    for exit_error in [true, false] {
        let mut src = identity_sources();
        src.exit_error = exit_error;
        if !exit_error {
            src.refuse = 2;
        }
        assert_eq!(req.verify_inputs(&mut src).unwrap_err(), Failure::Access);
        assert_eq!(src.closed, 1);
        assert_eq!(src.reads, src.files.len());
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn source_set_accounts_for_every_layer_without_extra_source_reads() {
    use serde_json::to_value;
    let dir = Temp::new();
    let layers = [
        ("base".into(), "designer_xml".into()),
        ("addon".into(), "designer_xml".into()),
    ];
    let request = identity_request(&dir, &layers);
    let mut src = identity_sources();
    let read = |src: &mut Source| to_value(request.run(src).unwrap()).unwrap();
    let original = read(&mut src);
    assert_eq!((src.reads, src.closed), (4, 1));
    let proof = &original["source_set"];
    assert_eq!(proof["schema"], 1);
    assert_eq!(proof["scope"], "retained-sources-v1");
    assert_eq!(proof["layers"], 2);
    assert_eq!(proof["files"], src.files.len());
    let others: usize = src
        .files
        .iter()
        .filter(|(p, _)| p.as_str() != FORM_MODULE)
        .map(|(_, v)| v.len())
        .sum();
    assert_eq!(proof["other_bytes"], others);
    assert_eq!(proof["snapshot_input_id"], original["module_input_id"]);
    assert_eq!(proof["source_set_id"].as_str().unwrap().len(), 64);
    src.reverse = true;
    assert_eq!(read(&mut src)["source_set"], *proof);
    assert_eq!((src.reads, src.closed), (7, 2));
    for peer in [API, ADDON, "addon/Прочее/empty.txt"] {
        let mut other = identity_sources();
        other.files.entry(peer.into()).or_default().push('x');
        let changed = read(&mut other);
        assert_eq!(changed["module_input_id"], original["module_input_id"]);
        assert_ne!(changed["source_set"]["other_sha256"], proof["other_sha256"]);
        assert_ne!(
            changed["source_set"]["source_set_id"],
            proof["source_set_id"]
        );
    }
    let reversed = [layers[1].clone(), layers[0].clone()];
    let swapped = to_value(identity_request(&dir, &reversed).run(&mut src).unwrap()).unwrap();
    assert_ne!(swapped["source_set"]["other_sha256"], proof["other_sha256"]);
    src.files
        .get_mut(FORM_MODULE)
        .unwrap()
        .push_str("// replacement");
    let selected = read(&mut src);
    assert_eq!(
        selected["source_set"]["other_sha256"],
        proof["other_sha256"]
    );
    assert_ne!(
        selected["source_set"]["source_set_id"],
        proof["source_set_id"]
    );
    assert!(!proof.to_string().contains("CommonModules"));
}

#[test]
fn module_source_reuses_the_verified_read_and_keeps_source_out_of_index_and_queries() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde_json::{json, Value};
    let dir = Temp::new();
    let layers = [
        ("base".into(), "designer_xml".into()),
        ("addon".into(), "designer_xml".into()),
    ];
    let request = identity_request(&dir, &layers);
    let mut src = identity_sources();
    let raw = "\u{feff}// СекретныйФрагмент\r\n".as_bytes();
    src.files
        .insert(FORM_MODULE.into(), String::from_utf8(raw.to_vec()).unwrap());
    let id = "11111111-1111-4111-8111-111111111111";
    let wire = request
        .module_source(&mut src, BatchOutput::Cli(id))
        .unwrap();
    assert!(wire.ends_with(b"}\n") && wire.iter().filter(|&&b| b == b'\n').count() == 1);
    assert_eq!((src.reads, src.closed), (4, 1));
    let envelope: Value = serde_json::from_slice(&wire).unwrap();
    assert_eq!(envelope["request_id"], id);
    let page = &envelope["result"]["module_source"];
    let sha = hex(digest(raw));
    assert_eq!(page["identity"]["sha256"], sha);
    assert_eq!(page["identity"]["object"]["uuid"], ITEM_ID);
    assert_eq!(page["identity"]["owner"]["uuid"], DOCUMENT_ID);
    let selection = json!({"source_ref": page["source"]["ref"], "identity":page["identity"],
        "snapshot_input_id":page["module_input_id"]});
    let report =
        rentgen_workbench_runtime::revision::compare(selection.to_string().as_bytes(), b"")
            .unwrap();
    assert_eq!(page["module_input_id"].as_str().unwrap().len(), 64);
    assert_eq!(report["module_input_id"], page["module_input_id"]);
    assert_eq!(
        page["source"],
        json!({
            "ref":{"snapshot":{"project_id":request.project,"snapshot_id":hex(request.snapshot),"manifest_hash":hex(request.snapshot)},
                   "layer_id":"base","relative_path":FORM_MODULE.strip_prefix("base/").unwrap(),"raw_sha256":sha},
            "raw_sha256":sha,"size_bytes":raw.len(),"encoding":"base64","data":STANDARD.encode(raw)
        })
    );
    src.reads = 0;
    let reply = request.module_source(&mut src, BatchOutput::Mcp).unwrap();
    let mut warm: Value = serde_json::from_slice(&reply).unwrap();
    assert_eq!((src.reads, src.closed), (3, 2));
    assert_eq!(
        warm.as_object_mut().unwrap().remove("source").unwrap(),
        page["source"]
    );
    assert_eq!(
        warm,
        serde_json::to_value(request.run(&mut src).unwrap()).unwrap()
    );
    for file in fs::read_dir(&dir.0).unwrap().flatten() {
        let image = fs::read(file.path()).unwrap();
        for value in [raw, STANDARD.encode(raw).as_bytes()] {
            assert!(!image.windows(value.len()).any(|s| s == value));
        }
    }
    // After encoding, before releasing any bytes to the caller.
    src.refuse = src.checks + 3;
    let next = request.module_source(&mut src, BatchOutput::Page);
    assert!(matches!(next, Err(Failure::Access)));
    assert_eq!(src.checks, src.refuse);
}

#[test]
fn verified_module_frame_reuses_the_selected_bytes_and_checks_access_after_encoding() {
    let dir = Temp::new();
    let layers = [
        ("base".into(), "designer_xml".into()),
        ("addon".into(), "designer_xml".into()),
    ];
    let req = identity_request(&dir, &layers);
    let mut src = identity_sources();
    let id = "11111111-1111-4111-8111-111111111111";
    let wire = req
        .verified_module_source(&mut src, BatchOutput::Cli(id))
        .unwrap();
    let page: serde_json::Value = serde_json::from_slice(&wire).unwrap();
    let verified = &page["result"]["module_source"];
    assert_eq!(page["request_id"], id);
    assert_eq!(verified["verification"]["files"], src.files.len());
    assert_eq!(
        verified["source"]["size_bytes"],
        verified["verification"]["module_bytes"]
    );
    assert_eq!((src.reads, src.closed, src.checks), (src.files.len(), 1, 3));
    src.read_log.sort();
    assert_eq!(src.read_log, src.files.keys().cloned().collect::<Vec<_>>());
    let mut denied = identity_sources();
    denied.refuse = 3;
    assert_eq!(
        req.verified_module_source(&mut denied, BatchOutput::Mcp)
            .unwrap_err(),
        Failure::Access
    );
    assert_eq!((denied.closed, denied.checks), (1, 3));
    let mut damaged = identity_sources();
    damaged.corrupt_path = Some(ADDON.into());
    assert_eq!(
        req.verified_module_source(&mut damaged, BatchOutput::Page)
            .unwrap_err(),
        Failure::InvalidSource
    );
    let mut large = identity_sources();
    large
        .files
        .insert(FORM_MODULE.into(), "z".repeat(640 * 1024 + 1));
    assert_eq!(
        req.verified_module_source(&mut large, BatchOutput::Mcp)
            .unwrap_err(),
        Failure::Limit
    );
    assert_eq!(large.reads, 0);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn module_source_checks_each_transport_limit_before_read_and_discards_failed_reads() {
    let dir = Temp::new();
    let layers = [
        ("base".into(), "designer_xml".into()),
        ("addon".into(), "designer_xml".into()),
    ];
    let request = identity_request(&dir, &layers);
    for (output, max) in [
        (BatchOutput::Mcp, 640 * 1024),
        (BatchOutput::Page, 1024 * 1024),
    ] {
        let mut src = identity_sources();
        src.files.insert(FORM_MODULE.into(), "x".repeat(max + 1));
        src.offline = true;
        assert!(matches!(
            request.module_source(&mut src, output),
            Err(Failure::Limit)
        ));
        assert_eq!(src.reads, 0);
        src.offline = false;
        src.files.get_mut(FORM_MODULE).unwrap().pop();
        assert!(request.module_source(&mut src, output).unwrap().len() > max);
        src.bad = true;
        assert!(matches!(
            request.module_source(&mut src, output),
            Err(Failure::InvalidSource)
        ));
        src.bad = false;
        src.exit_error = true;
        assert!(matches!(
            request.module_source(&mut src, output),
            Err(Failure::Access)
        ));
        src.exit_error = false;
        src.cancel = true;
        assert!(request.module_source(&mut src, output).is_err());
    }
}

#[test]
fn ordered_directory_reuses_only_complete_sorted_records_across_insertions_and_deletions() {
    let dir = Temp::new();
    let layers = [
        ("base".into(), "designer_xml".into()),
        ("addon".into(), "designer_xml".into()),
    ];
    let req = identity_request(&dir, &layers);
    let mut src = identity_sources();
    req.run(&mut src).unwrap();
    let file = fs::read_dir(&dir.0)
        .unwrap()
        .flatten()
        .map(|f| f.path())
        .find(|p| p.extension().is_some_and(|s| s == "rgs"))
        .unwrap();
    let image = fs::read(&file).unwrap();
    let prefix = 6 + 32 + 32;
    let end = image.len() - 32;
    let first = &image[prefix..];
    let path_len = u32::from_le_bytes(first[..4].try_into().unwrap()) as usize;
    let off = 4 + path_len + 32;
    let payload = u32::from_le_bytes(first[off..off + 4].try_into().unwrap()) as usize;
    let split = prefix + off + 4 + payload;
    assert!(split < end);
    for mut body in [
        [&image[..prefix], &image[split..end], &image[prefix..split]].concat(),
        [&image[..end], &image[prefix..split]].concat(),
        image[..end - 1].to_vec(),
    ] {
        body.extend(digest(&body));
        fs::write(&file, body).unwrap();
        let fresh = req.run(&mut src).unwrap();
        assert_eq!((fresh.scanned, fresh.reused), (3, 0));
        assert_eq!(fs::read(&file).unwrap(), image);
    }
    let extra = "base/CommonModules/AAA.xml";
    let descriptor = src.files["base/CommonModules/Api.xml"]
        .replace(">Api<", ">AAA<")
        .replace(
            "9c0642aa-3bb0-48f0-81f2-362bab9205a1",
            "9c0642aa-3bb0-48f0-81f2-362bab9205a2",
        );
    src.files.insert(extra.into(), descriptor);
    let inserted = req.run(&mut src).unwrap();
    assert_eq!((inserted.scanned, inserted.reused), (3, 1));
    src.files.remove(extra);
    let removed = req.run(&mut src).unwrap();
    assert_eq!((removed.scanned, removed.reused), (2, 1));
    assert_eq!(fs::read(&file).unwrap(), image);
}

#[test]
fn identity_reopens_only_nonselected_declarations_and_detects_changed_owners() {
    let dir = Temp::new();
    let layers = [
        ("base".into(), "designer_xml".into()),
        ("addon".into(), "designer_xml".into()),
    ];
    let mut request = identity_request(&dir, &layers);
    let mut src = identity_sources();
    let first = request.run(&mut src).unwrap();
    assert_eq!(
        (first.scanned, first.reused, first.identities, src.reads),
        (3, 0, 3, 4)
    );
    assert_eq!(first.identity.object.uuid, ITEM_ID);
    assert_eq!(first.identity.owner.unwrap().uuid, DOCUMENT_ID);
    src.reads = 0;
    let warm = request.run(&mut src).unwrap();
    assert_eq!((warm.scanned, warm.reused, src.reads), (2, 1, 3));
    assert_eq!(
        serde_json::to_value(warm.identity).unwrap(),
        serde_json::to_value(request.full_scan(&mut src).unwrap().identity).unwrap()
    );
    let file = fs::read_dir(&dir.0)
        .unwrap()
        .map(|f| f.unwrap().path())
        .find(|p| p.extension().is_some_and(|s| s == "rgs"))
        .unwrap();
    let image = fs::read(&file).unwrap();
    assert!(!image.windows(7).any(|p| p == b"<Form>I"));
    fs::write(&file, b"short").unwrap();
    assert_eq!(request.run(&mut src).unwrap().scanned, 3);
    assert_eq!(fs::read(&file).unwrap(), image);
    request.path = API;
    let api = request.run(&mut src).unwrap();
    assert!(api.identity.owner.is_none());
    assert_eq!((api.scanned, api.reused), (1, 2));
    request.path = FORM_MODULE;
    request.snapshot = [4; 32];
    let replacement = "6d493a08-e8f2-4c4b-a94b-0e5ef9e61333";
    src.files
        .insert(DOC.into(), src.files[DOC].replace(DOCUMENT_ID, replacement));
    let updated = request.run(&mut src).unwrap();
    assert_eq!(updated.identity.owner.unwrap().uuid, replacement);
    let changed = fs::read(&file).unwrap();
    let api = "base/CommonModules/Api.xml";
    src.files.insert(
        api.into(),
        src.files[api].replace(
            "9c0642aa-3bb0-48f0-81f2-362bab9205a1",
            &ITEM_ID.to_uppercase(),
        ),
    );
    assert!(matches!(request.run(&mut src), Err(Failure::InvalidSource)));
    assert_eq!(fs::read(&file).unwrap(), changed);
    src.files.remove(api);
    assert_eq!(request.run(&mut src).unwrap().identities, 2);
    src.files.remove(ITEM);
    assert!(matches!(request.run(&mut src), Err(Failure::InvalidSource)));
}

#[test]
fn identity_refuses_layer_aliases_mixed_formats_missing_relations_and_unverified_bytes() {
    let dir = Temp::new();
    let layers = [
        ("base".into(), "edt".into()),
        ("addon".into(), "unknown".into()),
    ];
    let request = identity_request(&dir, &layers);
    let mut src = identity_sources();
    let correct = src.files[DOC].clone();
    for (path, data) in [
        ("base/Documents/Order/Order.mdo", String::new()),
        ("base/Documents/ORDER.xml", correct.clone()),
        ("base/Unknown/Other.xml", correct.clone()),
        ("base/Unknown/Other.mdo", correct.clone()),
        ("base/Documents/Broken.xml", "<!DOCTYPE Bad><Bad/>".into()),
    ] {
        src.files.insert(path.into(), data);
        assert!(matches!(request.run(&mut src), Err(Failure::InvalidSource)));
        src.files.remove(path);
    }
    for changed in [
        correct.replace("<Form>Item</Form>", ""),
        correct.replace("Item", "Other"),
        correct.replace("Order", "Case"),
        correct.replace("MDClasses", "Other"),
    ] {
        src.files.insert(DOC.into(), changed);
        assert!(matches!(request.run(&mut src), Err(Failure::InvalidSource)));
    }
    src.files.insert(DOC.into(), correct);
    src.bad = true;
    assert!(matches!(request.run(&mut src), Err(Failure::InvalidSource)));
    src.bad = false;
    src.exit_error = true;
    assert!(matches!(request.run(&mut src), Err(Failure::Access)));
    src.exit_error = false;
    src.refuse = src.checks + 2;
    assert!(matches!(request.run(&mut src), Err(Failure::Access)));
    assert!(!fs::read_dir(&dir.0).unwrap().any(|f| f
        .unwrap()
        .path()
        .extension()
        .is_some_and(|s| s == "rgs")));
    src.refuse = 0;
    request.run(&mut src).unwrap();
    src.refuse = src.checks + 2;
    assert!(matches!(request.run(&mut src), Err(Failure::Access)));
    src.refuse = 0;
    src.reads = 0;
    src.cancel = true;
    assert!(matches!(request.run(&mut src), Err(Failure::Cancelled)));
}

const ADDON: &str = "addon/Documents/Order.xml";
const MDO: &str = "edt/Catalogs/Test/Test.mdo";
fn descriptors() -> Source {
    let mut src = sources();
    src.files.insert(DOC.into(), designer("Order", "shared"));
    src.files.insert(ADDON.into(), designer("Order", "shared"));
    src.files.insert(MDO.into(),r#"<md:Catalog xmlns:md="http://g5.1c.ru/v8/dt/metadata/mdclass" uuid="shared">
        <name>Test</name><synonym><key>en</key><value>Parts</value></synonym>
        <synonym><key>ru</key><value>Детали</value></synonym>
        <tabularSections><attributes><name>Артикул</name></attributes></tabularSections></md:Catalog>"#.into());
    src
}
fn layers() -> Vec<(String, String)> {
    [
        ("base", "designer_xml"),
        ("addon", "designer_xml"),
        ("edt", "edt"),
    ]
    .into_iter()
    .map(|(a, b)| (a.into(), b.into()))
    .collect()
}
fn metadata<'a>(
    dir: &'a Temp,
    layers: &'a [(String, String)],
    name: &'a str,
) -> metadata::Request<'a> {
    metadata::Request {
        cache: &dir.0,
        scope: [1; 32],
        snapshot: [2; 32],
        layers,
        name,
        layer: None,
        kind: None,
        offset: 0,
    }
}
#[test]
fn metadata_keeps_layers_distinct_rebinds_on_changes_and_does_not_replace_bsl() {
    let dir = Temp::new();
    let mut src = descriptors();
    let formats = layers();
    dir.request(Query::Summary).run(&mut src).unwrap();
    let bsl = fs::read(dir.image()).unwrap();
    let result = metadata(&dir, &formats, "СРОК поставки")
        .run(&mut src)
        .unwrap();
    assert_eq!(
        (
            result.scanned,
            result.reused,
            result.total_matches,
            result.fields,
            result.duplicate_uuid_owners
        ),
        (3, 0, 2, 3, 0)
    );
    assert_eq!(result.completeness, "supported_layer_inventory");
    assert_eq!(result.rows[0]["path"], DOC);
    assert_eq!(result.rows[1]["path"], ADDON);
    assert_eq!(result.rows[1]["matched_field"]["name"], "DueDate");
    assert_eq!(result.rows[1]["match"], "field_synonym");
    src.offline = true;
    let english = metadata(&dir, &formats, "delivery").run(&mut src).unwrap();
    assert_eq!(english.rows[0]["matched_field"]["synonym"], "Срок поставки");
    assert_eq!(english.rows[0]["matched_synonym"], "Delivery date");
    for q in ["ДеТаЛи", "parts", "Артикул", "Catalogs/Test/"] {
        let page = metadata(&dir, &formats, q).run(&mut src).unwrap();
        assert_eq!((page.scanned, page.reused, page.total_matches), (0, 3, 1));
        assert_eq!(page.rows[0]["path"], MDO);
        assert_eq!(page.rows[0]["synonym"], "Детали");
        if q == "parts" {
            assert_eq!(page.rows[0]["matched_synonym"], "Parts");
        } else {
            assert!(page.rows[0].get("matched_synonym").is_none());
        }
    }
    let mut req = metadata(&dir, &formats, "");
    req.layer = Some("base");
    req.kind = Some("document");
    assert_eq!(req.run(&mut src).unwrap().rows.len(), 1);
    src.offline = false;
    src.files.remove(ADDON);
    src.files.insert(DOC.into(), designer("Changed", "a"));
    src.files
        .insert("base/Documents/Twin.xml".into(), designer("Twin", "A"));
    req.snapshot = [3; 32];
    req.layer = None;
    let page = req.run(&mut src).unwrap();
    assert_eq!(
        (
            page.scanned,
            page.reused,
            page.total_matches,
            page.duplicate_uuid_owners
        ),
        (2, 1, 2, 2)
    );
    assert!(page
        .rows
        .iter()
        .all(|r| r["duplicate_uuid"] == true && r["uuid_status"] == "unverified"));
    assert_eq!(page.rows[0]["name"], "Changed");
    assert_eq!(fs::read(dir.image()).unwrap(), bsl);
}
#[test]
fn metadata_unknown_formats_bad_roots_and_empty_layers_stay_visible() {
    let dir = Temp::new();
    let mut src = descriptors();
    let mut formats = layers();
    metadata(&dir, &formats, "").run(&mut src).unwrap();
    formats[2].1 = "unknown".into();
    formats.push(("new".into(), "unknown".into()));
    src.offline = true;
    let page = metadata(&dir, &formats, "").run(&mut src).unwrap();
    assert_eq!(page.layers[2].reason, Some("edt_not_declared"));
    assert_eq!(page.layers[3].reason, Some("no_descriptors"));
    assert_eq!(page.total_matches, 2);
    src.offline = false;
    src.files
        .insert("base/Documents/Wrong.xml".into(), "<Catalog/>".into());
    let page = metadata(&dir, &formats, "").run(&mut src).unwrap();
    assert_eq!(page.completeness, "partial");
    assert_eq!(page.layers[0].reason, Some("invalid_descriptor"));
    assert_eq!(page.total_matches, 1);
    assert_eq!(page.rows[0]["path"], ADDON);
}
#[test]
fn metadata_pages_and_exit_failures_never_leak_or_publish_a_partial_image() {
    let dir = Temp::new();
    let formats = layers();
    let mut src = descriptors();
    let mut req = metadata(&dir, &formats, "");
    let all = req.run(&mut src).unwrap().rows;
    let image = dir
        .0
        .join(format!("{}.rgs", hex(metadata::storage_scope(req.scope))));
    let accepted = fs::read(&image).unwrap();
    src.budget = all
        .iter()
        .map(|r| serde_json::to_vec(r).unwrap().len())
        .max();
    src.offline = true;
    let mut rows = vec![];
    loop {
        let page = req.run(&mut src).unwrap();
        rows.extend(page.rows);
        if let Some(next) = page.next_offset {
            req.offset = next;
        } else {
            break;
        }
    }
    assert_eq!(all, rows);
    req.offset = 20;
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::InvalidQuery);
    req.offset = 0;
    src.exit_error = true;
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::Access);
    src.files.remove(DOC);
    req.snapshot = [9; 32];
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::Access);
    src.exit_error = false;
    src.refuse = src.checks + 2;
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::Access);
    assert_eq!(fs::read(image).unwrap(), accepted);
}
#[test]
fn byte_limited_pages_resume_without_losing_a_row_or_returning_a_stuck_cursor() {
    let dir = Temp::new();
    let mut source = sources();
    let mut req = dir.request(Query::Module(MAIN));
    let all = req.run(&mut source).unwrap().rows;
    source.budget = Some(
        all.iter()
            .map(|r| serde_json::to_vec(r).unwrap().len())
            .max()
            .unwrap(),
    );
    let mut joined = Vec::new();
    loop {
        let page = req.run(&mut source).unwrap();
        assert!(!page.rows.is_empty() && page.rows.len() < all.len());
        joined.extend(page.rows);
        if let Some(offset) = page.next_offset {
            assert_eq!(offset, joined.len());
            req.offset = offset;
        } else {
            break;
        }
    }
    assert_eq!(joined, all);
    source.budget = Some(1);
    assert_eq!(req.run(&mut source).unwrap_err(), Failure::Limit);
}

#[test]
fn failed_session_exit_hides_cold_and_warm_results_and_never_replaces_the_image() {
    let dir = Temp::new();
    let mut source = sources();
    let req = dir.request(Query::Summary);
    source.exit_error = true;
    assert_eq!(req.run(&mut source).unwrap_err(), Failure::Access);
    assert!(!dir.image().exists());
    source.exit_error = false;
    req.run(&mut source).unwrap();
    let accepted = fs::read(dir.image()).unwrap();
    source.exit_error = true;
    source.offline = true;
    assert_eq!(req.run(&mut source).unwrap_err(), Failure::Access);
    source.offline = false;
    source.files.remove(API);
    assert_eq!(req.run(&mut source).unwrap_err(), Failure::Access);
    assert_eq!(source.closed, 4);
    assert_eq!(fs::read(dir.image()).unwrap(), accepted);
}

#[test]
fn fresh_reader_matches_full_scan_and_removal_cannot_retain_a_binding() {
    let dir = Temp::new();
    let mut source = sources();
    let mut req = dir.request(Query::References(API, "work"));
    let first = req.run(&mut source).unwrap();
    assert_eq!((first.scanned, first.reused, first.rows.len()), (2, 0, 2));
    assert_eq!(first.rows[0]["kind"], "site");
    assert_eq!(first.rows[1]["kind"], "hypothesis");
    assert_eq!(first.rows[1]["candidate"]["line"], 2);
    let image = fs::read(dir.image()).unwrap();
    assert!(!image
        .windows(PRIVATE.len())
        .any(|w| w == PRIVATE.as_bytes()));
    source.offline = true;
    let second = req.run(&mut source).unwrap();
    assert_eq!((second.scanned, second.reused), (0, 2));
    assert_eq!(first.counts, second.counts);
    assert_eq!(first.rows, second.rows);
    assert_eq!(source.checks, 5);
    req.query = Query::Definitions("dup");
    assert_eq!(req.run(&mut source).unwrap().rows[0]["ambiguous"], true);
    req.query = Query::Module(MAIN);
    let old = req.run(&mut source).unwrap();
    assert_eq!(old.counts.candidates, 2);
    assert_eq!(old.counts.dynamic, 5);
    source.offline = false;
    source
        .files
        .insert(API.into(), "Procedure Work()\nEndProcedure".into());
    req.snapshot = [3; 32];
    let changed = req.run(&mut source).unwrap();
    assert_eq!(
        (changed.scanned, changed.reused, changed.counts.candidates),
        (1, 1, 1)
    );
    let empty = Temp::new();
    let rebuilt = empty.request(Query::Module(MAIN)).run(&mut source).unwrap();
    assert_eq!(changed.rows, rebuilt.rows);
    assert_eq!(changed.counts, rebuilt.counts);
    source.files.remove(API);
    source.offline = true;
    req.snapshot = [4; 32];
    let deleted = req.run(&mut source).unwrap();
    assert_eq!(
        (deleted.scanned, deleted.reused, deleted.counts.modules),
        (0, 1, 1)
    );
    assert!(deleted
        .rows
        .iter()
        .any(|r| r["binding"]["unresolved"] == "UnknownReceiver"));
}

#[test]
fn damaged_images_rebuild_scope_and_permissions_are_never_reused() {
    let dir = Temp::new();
    let mut src = sources();
    let mut req = dir.request(Query::Summary);
    req.run(&mut src).unwrap();
    let path = dir.image();
    let mut bytes = fs::read(&path).unwrap();
    bytes[13] ^= 1;
    for bad in [&bytes[..], &bytes[..10], &[]] {
        fs::write(&path, bad).unwrap();
        assert_eq!(req.run(&mut src).unwrap().scanned, 2);
    }
    req.scope = [5; 32];
    fs::copy(path, dir.0.join(format!("{}.rgs", hex(req.scope)))).unwrap();
    assert_eq!(req.run(&mut src).unwrap().scanned, 2);
    src.offline = true;
    for n in [1, 2] {
        src.refuse = src.checks + n;
        assert_eq!(req.run(&mut src).unwrap_err(), Failure::Access);
    }
}
#[test]
fn refused_write_bad_bytes_limits_and_cancellation_leave_previous_image() {
    let dir = Temp::new();
    let mut src = sources();
    let mut req = dir.request(Query::Dynamic);
    req.run(&mut src).unwrap();
    let prior = fs::read(dir.image()).unwrap();
    req.snapshot = [4; 32];
    src.files.insert(MAIN.into(), "Procedure Other()".into());
    src.refuse = src.checks + 2;
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::Access);
    src.bad = true;
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::InvalidSource);
    src.bad = false;
    src.reads = 0;
    src.cancel = true;
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::Cancelled);
    src.cancel = false;
    src.files.insert("BASE/A.bsl".into(), "".into());
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::InvalidSource);
    src.files.remove("BASE/A.bsl");
    src.files
        .insert(MAIN.into(), "x".repeat(16 * 1024 * 1024 + 1));
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::Limit);
    assert_eq!(fs::read(dir.image()).unwrap(), prior);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

#[test]
fn locked_store_fails_without_overwriting_and_pages_do_not_drop_dynamic_sites() {
    let dir = Temp::new();
    let mut req = dir.request(Query::Dynamic);
    let mut src = Source::default();
    src.files.insert(
        MAIN.into(),
        format!("Procedure A()\n{}EndProcedure", "Execute(s);\n".repeat(201)),
    );
    let first = req.run(&mut src).unwrap();
    assert_eq!(first.rows.len(), 200);
    req.offset = first.next_offset.unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.image().with_extension("lock"))
        .unwrap();
    lock.try_lock().unwrap();
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::Busy);
    drop(lock);
    let last = req.run(&mut src).unwrap();
    assert_eq!(last.next_offset, None);
    assert_eq!(last.rows.len(), 1);
    assert_eq!(last.rows[0]["line"], 202);
}

#[test]
fn designer_and_edt_handlers_stay_bound_to_their_own_layers() {
    let dir = Temp::new();
    let mut src = Source::default();
    let edt = "edt/Catalogs/A/Forms/F/Module.bsl";
    let designer = "base/Catalogs/A/Forms/F/Ext/Form/Module.bsl";
    for (p, s) in [
        (edt, "\nProcedure Open()"),
        ("edt/Catalogs/A/A.mdo", ""),
        (
            "edt/Catalogs/A/Forms/F/Form.form",
            r#"<f:Form xmlns:f="http://g5.1c.ru/v8/dt/form"><handlers><event>Click</event><name>Open</name></handlers></f:Form>"#,
        ),
        (designer, "Procedure Open()"),
        ("base/Catalogs/A.xml", ""),
        (
            "base/Catalogs/A/Forms/F/Ext/Form.xml",
            "<Form><Events><Event>Op<![CDATA[en]]></Event><Event>Absent</Event></Events></Form>",
        ),
    ] {
        src.files.insert(p.into(), s.into());
    }
    let result = dir
        .request(Query::References(designer, "Open"))
        .run(&mut src)
        .unwrap();
    assert_eq!(
        (
            result.counts.forms,
            result.counts.handlers,
            result.counts.linked
        ),
        (2, 3, 2)
    );
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0]["line"], 1);
    let reopened = dir
        .request(Query::References(edt, "Open"))
        .run(&mut src)
        .unwrap();
    assert_eq!(reopened.rows[0]["line"], 2);
    src.files.remove("edt/Catalogs/A/A.mdo");
    let missing = dir.request(Query::Module(edt)).run(&mut src).unwrap();
    assert_eq!(missing.counts.linked, 1);
    src.files.remove(designer);
    let all = dir.request(Query::Handlers).run(&mut src).unwrap();
    assert_eq!(all.rows.len(), 3);
    assert_eq!(all.rows[0]["unresolved"], "MODULE_NOT_FOUND");
    src.files.insert(
        "base/Catalogs/A/Forms/F/Ext/Form.xml".into(),
        "<!DOCTYPE Form><Form/>".into(),
    );
    assert_eq!(
        dir.request(Query::Summary).run(&mut src).unwrap_err(),
        Failure::InvalidForm
    );
}

#[test]
fn edt_provider_requires_the_same_layer_descriptor_after_restart() {
    let dir = Temp::new();
    let mut source = sources();
    let path = "edt/CommonModules/Api/Module.bsl";
    let owner = "edt/CommonModules/Api/Api.mdo";
    let api = source.files.remove(API).unwrap();
    source.files.insert(path.into(), api);
    source.files.insert(owner.into(), "<CommonModule/>".into());
    let mut req = dir.request(Query::References(path, "Work"));
    let first = req.run(&mut source).unwrap();
    assert_eq!(first.rows.len(), 2);
    source.files.remove(owner);
    source.files.insert(
        "other/CommonModules/Api/Api.mdo".into(),
        "<CommonModule/>".into(),
    );
    source.offline = true;
    req.snapshot = [5; 32];
    let next = req.run(&mut source).unwrap();
    assert!(next.rows.is_empty());
    assert_eq!(next.reused, 2);
}
