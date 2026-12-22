//! Offline measurement over a trusted extracted corpus. File enumeration and
//! hashing stand in for the existing inventory and are timed separately.
use rentgen_workbench_runtime::{digest, semantic::*};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Instant,
};
struct Corpus {
    root: PathBuf,
    entries: Vec<Entry>,
}
impl Corpus {
    fn walk(&mut self, root: &Path) {
        assert!(root.symlink_metadata().unwrap().is_dir());
        for item in fs::read_dir(root).unwrap() {
            let item = item.unwrap();
            let path = item.path();
            let kind = item.file_type().unwrap();
            if kind.is_dir() {
                self.walk(&path);
                continue;
            }
            assert!(kind.is_file());
            let name = path
                .strip_prefix(&self.root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            if name.ends_with(".bsl")
                || name == "base/Configuration.xml"
                || name.ends_with("/Ext/Form.xml")
                || name.ends_with("/Form.form")
                || (name.ends_with(".xml") && name.split('/').count() == 3)
                || name.ends_with(".mdo")
            {
                assert!(item.metadata().unwrap().len() <= 16 * 1024 * 1024);
                let bytes = fs::read(path).unwrap();
                self.entries.push(Entry {
                    path: name,
                    sha: digest(&bytes),
                    size: bytes.len(),
                });
            }
        }
    }
}
impl Capture for Corpus {
    fn authorize(&mut self) -> Result<()> {
        Ok(())
    }
    fn inventory(&mut self) -> Result<Vec<Entry>> {
        Ok(self.entries.clone())
    }
    fn read(&mut self, entry: &Entry) -> Result<Vec<u8>> {
        Ok(fs::read(self.root.join(&entry.path))?)
    }
}
fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    assert!(
        matches!(args.len(), 3 | 4),
        "DATA CACHE EXPECTED_SCANS [METADATA_NAME] or DATA CACHE literal-{{full,index,audit,pages}} NAME"
    );
    let root = PathBuf::from(&args[0]);
    let cache = Path::new(&args[1]);
    let mode = args[2].to_str().unwrap();
    let start = Instant::now();
    let mut corpus = Corpus {
        root: root.clone(),
        entries: vec![],
    };
    corpus.walk(&root);
    corpus.entries.sort_by(|a, b| a.path.cmp(&b.path));
    let mut h = Sha256::new();
    for e in &corpus.entries {
        h.update(e.path.as_bytes());
        h.update([0]);
        h.update(e.sha);
    }
    let snapshot = h.finalize().into();
    let inventory_ms = start.elapsed().as_secs_f64() * 1000.;
    if matches!(
        mode,
        "literal-full" | "literal-index" | "literal-audit" | "literal-pages"
    ) {
        let name = args[3].to_str().unwrap();
        let scope = [8; 32];
        let req = text::Request {
            scope,
            snapshot,
            cache,
            name,
            offset: 0,
        };
        if mode == "literal-audit" {
            audit(req, &mut corpus);
            return;
        }
        if mode == "literal-pages" {
            pages(req, &mut corpus, inventory_ms);
            return;
        }
        let start = Instant::now();
        let reply = if mode == "literal-full" {
            req.full_scan(&mut corpus)
        } else {
            req.run(&mut corpus)
        }
        .unwrap();
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.;
        let bytes = if mode == "literal-full" {
            0
        } else {
            fs::metadata(cache.join(format!("{}.rgs", hex(text::storage_scope(scope)))))
                .unwrap()
                .len()
        };
        assert_eq!(reply.scanned + reply.reused, reply.modules);
        println!(
            "{}",
            json!({"inventory_ms":inventory_ms,"operation_ms":elapsed_ms,"cache_bytes":bytes,
            "scanned":reply.scanned,"reused":reply.reused,"read_modules":reply.read_modules,
            "read_bytes":reply.read_bytes,"modules":reply.modules,"total_matches":reply.total_matches,
            "next_offset":reply.next_offset,"result_sha256":hex(digest(&serde_json::to_vec(&reply.rows).unwrap()))})
        );
        return;
    }
    let expected: usize = mode.parse().unwrap();
    if let Some(name) = args.get(3) {
        let scope = [8; 32];
        let layers = [("base".to_owned(), "designer_xml".to_owned())];
        let req = metadata::Request {
            scope,
            snapshot,
            cache,
            layers: &layers,
            layer: None,
            kind: None,
            name: name.to_str().unwrap(),
            offset: 0,
        };
        let start = Instant::now();
        let reply = req.run(&mut corpus).unwrap();
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.;
        let key = hex(metadata::storage_scope(scope));
        let bytes = fs::metadata(cache.join(format!("{key}.rgs")))
            .unwrap()
            .len();
        assert_eq!(reply.scanned, expected);
        assert_eq!(reply.completeness, "supported_layer_inventory");
        assert_eq!(reply.scanned + reply.reused, reply.layers[0].candidates);
        assert_eq!(reply.rows.len(), reply.total_matches);
        println!(
            "{}",
            json!({"inventory_ms":inventory_ms,"operation_ms":elapsed_ms,"cache_bytes":bytes,
            "scanned":reply.scanned,"reused":reply.reused,"objects":reply.layers[0].objects,"fields":reply.fields,
            "matches":reply.total_matches,"result_sha256":hex(digest(&serde_json::to_vec(&reply.rows).unwrap()))})
        );
        return;
    }
    let req = Request {
        scope: [8; 32],
        snapshot,
        cache,
        query: Query::Summary,
        offset: 0,
    };
    let start = Instant::now();
    let reply = req.run(&mut corpus).unwrap();
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.;
    let bytes = fs::metadata(cache.join(format!("{}.rgs", reply.scope)))
        .unwrap()
        .len();
    println!(
        "{}",
        json!({"inventory_ms":inventory_ms,"operation_ms":elapsed_ms,"cache_bytes":bytes,"result":reply})
    );
    assert_eq!(reply.scanned, expected);
    assert_eq!(
        reply.scanned + reply.reused,
        reply.counts.modules + reply.counts.forms
    );
}

// Use the same harness on both implementations. Retain just one page and
// stream the canonical array into the digest used by the independent oracle.
fn pages(mut request: text::Request<'_>, corpus: &mut Corpus, inventory_ms: f64) {
    let mut digest = Sha256::new();
    digest.update(b"[");
    let mut matches = 0;
    let mut samples = Vec::new();
    let mut total = None;
    let mut operation_us = 0u128;
    let mut reads = 0;
    let mut bytes = 0u64;
    loop {
        let start = Instant::now();
        let reply = request.run(corpus).unwrap();
        let elapsed = start.elapsed().as_micros();
        operation_us += elapsed;
        assert_eq!(
            reply.total_matches,
            *total.get_or_insert(reply.total_matches)
        );
        assert_eq!(reply.scanned + reply.reused, reply.modules);
        for row in &reply.rows {
            if matches != 0 {
                digest.update(b",");
            }
            digest.update(serde_json::to_vec(row).unwrap());
            matches += 1;
        }
        reads += reply.read_modules;
        bytes += reply.read_bytes as u64;
        samples.push(json!({"offset":request.offset,"rows":reply.rows.len(),
            "read_modules":reply.read_modules,"read_bytes":reply.read_bytes,
            "elapsed_us":elapsed}));
        if let Some(next) = reply.next_offset {
            assert!(next == matches && next > request.offset && next < reply.total_matches);
            request.offset = next;
        } else {
            assert_eq!(matches, reply.total_matches);
            break;
        }
    }
    digest.update(b"]");
    println!(
        "{}",
        json!({"inventory_ms":inventory_ms,"operation_us":operation_us,
        "pages":samples.len(),"samples":samples,"read_modules":reads,"read_bytes":bytes,
        "matches":matches,"sha256":hex(digest.finalize().into())})
    );
}

// A deliberately simple reference that does not share substring matching,
// line accounting, pagination or candidate filtering with the product.
fn audit(mut request: text::Request<'_>, corpus: &mut Corpus) {
    let mut expected = vec![];
    let mut matched = 0;
    let mut modules = corpus
        .entries
        .iter()
        .filter(|e| e.path.ends_with(".bsl"))
        .collect::<Vec<_>>();
    modules.sort_by_cached_key(|e| rentgen_workbench_runtime::key(&e.path));
    for entry in modules {
        let raw = fs::read_to_string(corpus.root.join(&entry.path)).unwrap();
        assert_eq!(digest(raw.as_bytes()), entry.sha);
        let normalized = raw
            .strip_prefix('\u{feff}')
            .unwrap_or(&raw)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let before = expected.len();
        for (line_no, line) in normalized.split('\n').enumerate() {
            for (column, (byte, _)) in line.char_indices().enumerate() {
                if line[byte..].starts_with(request.name) {
                    assert!(
                        expected.len() < 100_000,
                        "Audit corpus exceeds the independent oracle budget"
                    );
                    expected.push(
                        json!({"kind":"text","path":entry.path,"sha256":hex(entry.sha),
                        "line":line_no+1,"column":column+1,"length":request.name.chars().count()}),
                    );
                }
            }
        }
        matched += usize::from(before != expected.len());
    }
    let mut pages = 0;
    loop {
        let reply = request.run(corpus).unwrap();
        let end = request.offset + reply.rows.len();
        assert!(
            reply.total_matches == expected.len()
                && expected.get(request.offset..end) == Some(&reply.rows[..]),
            "Literal result differs at offset {}",
            request.offset
        );
        pages += 1;
        if let Some(next) = reply.next_offset {
            assert!(next == end && next > request.offset && next < expected.len());
            request.offset = next;
        } else {
            assert_eq!(end, expected.len());
            break;
        }
    }
    println!(
        "{}",
        json!({"pages":pages,"matches":expected.len(),"matched_modules":matched,
        "all_rows_identical":true,"sha256":hex(digest(&serde_json::to_vec(&expected).unwrap()))})
    );
}
