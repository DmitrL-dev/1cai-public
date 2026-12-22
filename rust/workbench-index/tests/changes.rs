use rentgen_workbench_index::*;
use std::collections::BTreeMap;

fn index() -> Index {
    Index::new(
        [1; 32],
        Limits {
            modules: 128,
            facts: 1024,
        },
    )
}
fn module(name: &str, line: u8, exported: bool, receiver: &str) -> Module {
    let mut m = Module {
        digest: [line; 32],
        common: Some(name.into()),
        definitions: BTreeMap::new(),
        dynamic: vec![],
        sites: vec![
            Call {
                line: 1,
                column: 1,
                target: Target::Direct("local".into()),
            },
            Call {
                line: 1,
                column: 5,
                target: Target::Qualified {
                    receiver: receiver.into(),
                    name: "run".into(),
                },
            },
            Call {
                line: 1,
                column: 15,
                target: Target::Computed,
            },
            Call {
                line: 2,
                column: 1,
                target: Target::Unsupported,
            },
        ],
    };
    m.declare(
        "local".into(),
        Declaration {
            line: 1,
            exported: false,
        },
    );
    m.declare(
        "run".into(),
        Declaration {
            line: line as u32,
            exported,
        },
    );
    m
}
fn one(path: &str, m: Option<Module>) -> Changes {
    BTreeMap::from([(path.into(), m)])
}
fn update(x: &mut Index, path: &str, m: Option<Module>) -> Update {
    x.apply(x.revision(), one(path, m), || true).unwrap()
}
fn bindings<'a>(x: &'a Index, path: &str) -> &'a [Binding] {
    x.lookup(x.revision(), path).unwrap().unwrap().1
}
#[test]
fn resolution_preserves_unknowns_and_tracks_old_and_new_receivers() {
    use Unresolved::*;
    let mut x = index();
    update(&mut x, "base/a", Some(module("a", 1, true, "b")));
    update(&mut x, "base/c", Some(module("c", 1, true, "d")));
    assert_eq!(bindings(&x, "base/a")[1], Err(UnknownReceiver));
    assert_eq!(bindings(&x, "base/a")[2], Err(ComputedReceiver));
    assert_eq!(bindings(&x, "base/a")[3], Err(UnsupportedReceiver));
    assert!(bindings(&x, "base/a")[0].is_ok());
    assert_eq!(
        update(&mut x, "base/b", Some(module("b", 2, false, "a"))).rebound,
        2
    );
    assert_eq!(bindings(&x, "base/a")[1], Err(NotExported));
    update(&mut x, "base/b", Some(module("b", 3, true, "a")));
    assert_eq!(bindings(&x, "base/a")[1].as_ref().unwrap().digest, [3; 32]);
    update(&mut x, "addon/b", Some(module("b", 3, true, "a")));
    assert_eq!(bindings(&x, "base/a")[1], Err(AmbiguousReceiver));
    update(&mut x, "base/b", None);
    assert_eq!(
        &*bindings(&x, "base/a")[1].as_ref().unwrap().module,
        "addon/b"
    );
    let mut bad = module("b", 4, true, "a");
    bad.declare(
        "run".into(),
        Declaration {
            line: 8,
            exported: true,
        },
    );
    update(&mut x, "addon/b", Some(bad));
    assert_eq!(bindings(&x, "base/a")[1], Err(AmbiguousTarget));
    let mut changed = module("b", 5, true, "a");
    changed.definitions.remove("run");
    update(&mut x, "addon/b", Some(changed));
    assert_eq!(bindings(&x, "base/a")[1], Err(UnknownTarget));
    assert_eq!(
        update(&mut x, "addon/b", Some(module("d", 6, true, "a"))).rebound,
        3
    );
    assert_eq!(bindings(&x, "base/a")[1], Err(UnknownReceiver));
    assert!(bindings(&x, "base/c")[1].is_ok());
    assert_eq!(
        update(&mut x, "addon/b", Some(module("d", 6, true, "a"))).rebound,
        0
    );
}

#[test]
fn rejects_foreign_stale_cancelled_overflow_and_inconsistent_updates_atomically() {
    let mut x = Index::new(
        [1; 32],
        Limits {
            modules: 2,
            facts: 12,
        },
    );
    let initial = x.revision();
    let v = update(&mut x, "a", Some(module("a", 1, true, "b"))).revision;
    let delta = one("b", Some(module("b", 2, true, "a")));
    for rev in [
        initial,
        Revision {
            scope: [2; 32],
            ..v
        },
    ] {
        assert_eq!(x.apply(rev, delta.clone(), || true), Err(Error::Stale));
        assert_eq!(x.lookup(rev, "a"), Err(Error::Stale));
    }
    let mut calls = 0;
    let batch = x
        .apply(v, delta.clone(), || {
            calls += 1;
            true
        })
        .unwrap();
    assert_eq!(batch.sites, 8);
    assert_eq!(batch.reused_bindings, 3);
    let before = bindings(&x, "a").to_vec();
    let v = x.revision();
    assert_eq!(
        x.apply(v, one("c", Some(module("c", 3, true, "a"))), || true),
        Err(Error::Capacity)
    );
    assert_eq!(
        x.apply(v, one("b", Some(module("b", 2, false, "a"))), || true),
        Err(Error::BadDelta)
    );
    assert_eq!(
        x.apply(v, one("unknown", None), || true),
        Err(Error::BadDelta)
    );
    for stop in 1..=calls {
        let mut n = 0;
        let outcome = x.apply(v, one("b", Some(module("b", 3, false, "a"))), || {
            n += 1;
            n != stop
        });
        assert_eq!(outcome, Err(Error::Cancelled));
        assert_eq!(x.revision(), v);
        assert_eq!(bindings(&x, "a"), before);
    }
    let mut batch = one("b", None);
    batch.insert("addon/b".into(), Some(module("b", 3, true, "a")));
    x.apply(v, batch, || true).unwrap();
    assert_eq!(&*bindings(&x, "a")[1].as_ref().unwrap().module, "addon/b");
}

#[test]
fn incremental_matches_rebuild_after_repeated_mixed_batches() {
    let mut x = index();
    let mut state = Changes::new();
    let mut seed = 9u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed >> 32
    };
    for n in 0..300 {
        let mut batch = Changes::new();
        for _ in 0..4 {
            let path: Key = format!("layer{}/m{}", next() % 2, next() % 24).into();
            if next() % 5 == 0 && state.contains_key(&path) {
                batch.insert(path, None);
            } else {
                let mut m = module(
                    &format!("m{}", next() % 24),
                    1 + (n % 250) as u8,
                    next() % 2 == 0,
                    &format!("m{}", next() % 24),
                );
                m.digest[..4].copy_from_slice(&(n as u32).to_le_bytes());
                batch.insert(path, Some(m));
            }
        }
        for (p, m) in &batch {
            if m.is_some() {
                state.insert(p.clone(), m.clone());
            } else {
                state.remove(p);
            }
        }
        x.apply(x.revision(), batch, || true).unwrap();
        let mut full = index();
        full.apply(full.revision(), state.clone(), || true).unwrap();
        for i in 0..48 {
            let path = format!("layer{}/m{}", i / 24, i % 24);
            assert_eq!(
                x.lookup(x.revision(), &path),
                full.lookup(full.revision(), &path)
            );
        }
    }
}
