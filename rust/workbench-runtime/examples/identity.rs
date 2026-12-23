//! Offline measurement over a trusted extracted corpus. File enumeration and
//! hashing stand in for the existing inventory and are timed separately.
use rentgen_workbench_runtime::semantic::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    env,
    path::{Path, PathBuf},
    time::Instant,
};
#[path = "support/corpus.rs"]
mod corpus;
use corpus::Corpus;

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    assert_eq!(
        args.len(),
        4,
        "DATA CACHE identity-{{full,index,verify}} PATH"
    );
    let root = PathBuf::from(&args[0]);
    let cache = Path::new(&args[1]);
    let mode = args[2].to_str().unwrap();
    let start = Instant::now();
    let mut corpus = Corpus {
        root: root.clone(),
        entries: vec![],
    };
    corpus.walk(&root, true);
    corpus.entries.sort_by(|a, b| a.path.cmp(&b.path));
    let mut h = Sha256::new();
    for e in &corpus.entries {
        h.update(e.path.as_bytes());
        h.update([0]);
        h.update(e.sha);
    }
    let snapshot = h.finalize().into();
    let inventory_ms = start.elapsed().as_secs_f64() * 1000.;
    let layers = [("base".to_owned(), "designer_xml".to_owned())];
    let req = identity::Request {
        project: "11111111-1111-4111-8111-111111111111",
        scope: [8; 32],
        snapshot,
        cache,
        layers: &layers,
        path: args[3].to_str().unwrap(),
    };
    let start = Instant::now();
    let page = match mode {
        "identity-full" => req.full_scan(&mut corpus),
        "identity-index" => req.run(&mut corpus),
        "identity-verify" => req.verify_inputs(&mut corpus),
        _ => panic!("unknown identity measurement"),
    }
    .unwrap();
    let operation_ms = start.elapsed().as_secs_f64() * 1000.;
    println!(
        "{}",
        json!({"inventory_ms":inventory_ms,"operation_ms":operation_ms,"result":page})
    );
}
