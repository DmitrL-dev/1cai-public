//! Binding-only comparison. Both variants receive ready, normalized module facts.
use rentgen_workbench_index::*;
use std::{collections::BTreeMap, time::Instant};
fn path(i: usize) -> Key {
    format!("base/commonmodules/m{i}/ext/module.bsl").into()
}
fn module(i: usize, total: usize, revision: u8) -> Module {
    let mut m = Module {
        digest: [revision; 32],
        common: Some(format!("m{i}").into()),
        definitions: BTreeMap::new(),
        dynamic: vec![],
        sites: vec![Call {
            line: 3,
            column: 2,
            target: Target::Qualified {
                receiver: format!("m{}", (i + 1) % total).into(),
                name: "shared".into(),
            },
        }],
    };
    m.declare(
        "shared".into(),
        Declaration {
            line: 1,
            exported: revision == 1,
        },
    );
    m
}
fn build(limits: Limits, facts: Changes) -> Index {
    let mut x = Index::new([1; 32], limits);
    x.apply(x.revision(), facts, || true).unwrap();
    x
}
fn main() {
    println!("shape,modules,sample,full_ns,incremental_ns,rebound,sites");
    for n in [4000, 20000, 36000] {
        for (shape, receivers, affected) in [("ring", n, 2), ("hub", 1, n)] {
            let limits = Limits {
                modules: n,
                facts: n * 2,
            };
            let mut base: Changes = (0..n)
                .map(|i| (path(i), Some(module(i, receivers, 1))))
                .collect();
            let mut live = build(limits, base.clone());
            for step in 0..11 {
                let m = Some(module(0, receivers, if step % 2 == 0 { 2 } else { 1 }));
                base.insert(path(0), m.clone());
                let delta = Changes::from([(path(0), m)]);
                let facts = base.clone();
                let full = || {
                    let start = Instant::now();
                    let view = build(limits, facts);
                    (view, start.elapsed())
                };
                let partial = || {
                    let start = Instant::now();
                    let update = live.apply(live.revision(), delta, || true).unwrap();
                    (update, start.elapsed())
                };
                let ((view, a), (update, b)) = if step % 2 == 0 {
                    (full(), partial())
                } else {
                    let tmp = partial();
                    (full(), tmp)
                };
                assert_eq!((update.rebound, update.sites), (affected, affected));
                for key in base.keys() {
                    assert_eq!(
                        view.lookup(view.revision(), key),
                        live.lookup(live.revision(), key)
                    );
                }
                if step != 0 {
                    println!(
                        "{shape},{n},{step},{},{},{},{}",
                        a.as_nanos(),
                        b.as_nanos(),
                        update.rebound,
                        update.sites
                    );
                }
            }
        }
    }
}
