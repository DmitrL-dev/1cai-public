//! Test-only adapter for workbench-index/verify.py. Reads raw UTF-8 modules,
//! independently of the normalized Go facts consumed by the fixture example.
use rentgen_workbench_index::{Limits, Unresolved::*};
use rentgen_workbench_runtime::{digest, path_key, Edit, Runtime};
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
};

fn main() {
    let mut runtime = Runtime::new(
        [1; 32],
        Limits {
            modules: 20_000,
            facts: 3_000_000,
        },
    );
    let mut previous = BTreeMap::<String, String>::new();
    for line in io::stdin().lock().lines() {
        let sources: BTreeMap<String, String> = serde_json::from_str(&line.unwrap()).unwrap();
        let mut edits = vec![];
        for path in previous.keys() {
            if !sources.contains_key(path) {
                edits.push(Edit {
                    path,
                    content: None,
                })
            }
        }
        let mut count = 0;
        for (path, text) in &sources {
            let changed = previous.get(path) != Some(text);
            count += usize::from(changed);
            edits.push(Edit {
                path,
                content: Some((digest(text.as_bytes()), changed.then_some(text.as_str()))),
            });
        }
        let batch = runtime
            .apply(runtime.index().revision(), edits, || true)
            .unwrap();
        assert_eq!(batch.scanned, count);
        let mut rows = vec![];
        for path in sources.keys() {
            let path = path_key(path).unwrap();
            let (module, bindings) = runtime
                .index()
                .lookup(batch.update.revision, &path)
                .unwrap()
                .unwrap();
            for (site, b) in module.sites.iter().zip(bindings) {
                let value = match b {
                    Ok(s) => format!("{}:{}", s.module, s.line),
                    Err(ComputedReceiver) => "computed_receiver".into(),
                    Err(UnsupportedReceiver) => "unsupported_receiver".into(),
                    Err(UnknownReceiver) => "unknown_receiver".into(),
                    Err(AmbiguousReceiver) => "ambiguous_receiver".into(),
                    Err(UnknownTarget) => "unknown_target".into(),
                    Err(AmbiguousTarget) => "ambiguous_target".into(),
                    Err(NotExported) => "not_exported".into(),
                };
                rows.push(format!("{}:{}:{}\t{}", path, site.line, site.column, value));
            }
        }
        println!("{}", serde_json::to_string(&rows).unwrap());
        previous = sources;
    }
}
