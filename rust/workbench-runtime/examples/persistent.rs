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
        "DATA CACHE EXPECTED_SCANS [METADATA_NAME]"
    );
    let root = PathBuf::from(&args[0]);
    let cache = Path::new(&args[1]);
    let expected: usize = args[2].to_str().unwrap().parse().unwrap();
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
