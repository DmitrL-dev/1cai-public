//! Offline comparison on the same trusted corpus as examples/persistent.rs.
//! Print only counts, timing and digests unless the local reviewer opts in
//! to inspecting source references with --rows.
#[path = "support/corpus.rs"]
mod corpus;
use corpus::Corpus;
use rentgen_workbench_runtime::{digest, semantic::*};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    path::{Path, PathBuf},
    time::Instant,
};

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    assert!(
        args.len() == 3 || args.len() == 4 && args[3] == "--rows",
        "DATA CACHE handlers|unlinked [--rows]"
    );
    let root = PathBuf::from(&args[0]);
    let cache = Path::new(&args[1]);
    let query = match args[2].to_str() {
        Some("handlers") => Query::Handlers,
        Some("unlinked") => Query::Unlinked,
        _ => panic!("unknown query"),
    };
    let mut corpus = Corpus {
        root: root.clone(),
        entries: vec![],
    };
    let start = Instant::now();
    corpus.walk(&root, false);
    corpus.entries.sort_by(|a, b| a.path.cmp(&b.path));
    let mut hasher = Sha256::new();
    for e in &corpus.entries {
        hasher.update(e.path.as_bytes());
        hasher.update([0]);
        hasher.update(e.sha);
    }
    let snapshot = hasher.finalize().into();
    let inventory_us = start.elapsed().as_micros();
    let mut pending = Vec::new();
    let mut counts = None;
    let mut offset = 0;
    let mut pages = 0;
    let mut scanned = 0;
    let mut fetched = 0;
    let start = Instant::now();
    loop {
        let reply = Request {
            scope: [8; 32],
            snapshot,
            cache,
            query,
            offset,
        }
        .run(&mut corpus)
        .unwrap();
        if let Some(prior) = &counts {
            assert_eq!(&reply.counts, prior);
        }
        assert_eq!(
            reply.scanned + reply.reused,
            reply.counts.modules + reply.counts.forms
        );
        pages += 1;
        counts = Some(reply.counts);
        scanned += reply.scanned;
        fetched += reply.rows.len();
        pending.extend(
            reply
                .rows
                .into_iter()
                .filter(|row| !row["unresolved"].is_null()),
        );
        let Some(next) = reply.next_offset else { break };
        assert!(next > offset && next == fetched);
        offset = next;
    }
    let operation_us = start.elapsed().as_micros();
    let counts = counts.unwrap();
    let expected = counts.handlers - counts.linked;
    assert_eq!(pending.len(), expected);
    let filtered = matches!(query, Query::Unlinked);
    assert_eq!(fetched, if filtered { expected } else { counts.handlers });
    let mut codes = BTreeMap::new();
    let mut projected = pending.clone();
    if filtered {
        for row in &mut projected {
            assert!(row["line"].is_null());
            assert!(row["form_line"].as_u64().unwrap() > 0);
            assert!(row["event_ordinal"].as_u64().unwrap() > 0);
            *codes
                .entry(row["evidence"].as_str().unwrap().to_owned())
                .or_insert(0usize) += 1;
            for field in ["evidence", "hint_line", "form_line", "event_ordinal"] {
                assert!(row.as_object_mut().unwrap().remove(field).is_some());
            }
        }
    }
    let hash = |v: &[Value]| hex(digest(&serde_json::to_vec(v).unwrap()));
    let mut result = json!({"snapshot":hex(snapshot),"inventory_us":inventory_us,
        "operation_us":operation_us,"query":args[2].to_str().unwrap(),"scanned":scanned,
        "pages":pages,"handlers":counts.handlers,"linked":counts.linked,
        "fetched":fetched,"unresolved":expected,"codes":codes,
        "rows_sha256":hash(&pending),"projected_sha256":hash(&projected)});
    if args.len() == 4 {
        result["rows"] = Value::Array(pending);
    }
    println!("{result}");
}
