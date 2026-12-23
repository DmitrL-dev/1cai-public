//! Offline test adapter. Only trusted, normalized facts from verify.py.
use rentgen_workbench_index::*;
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
};

fn result(binding: &Binding) -> String {
    use Unresolved::*;
    match binding {
        Ok(symbol) => return format!("{}:{}", symbol.module, symbol.line),
        Err(ComputedReceiver) => "computed_receiver",
        Err(UnsupportedReceiver) => "unsupported_receiver",
        Err(UnknownReceiver) => "unknown_receiver",
        Err(AmbiguousReceiver) => "ambiguous_receiver",
        Err(UnknownTarget) => "unknown_target",
        Err(AmbiguousTarget) => "ambiguous_target",
        Err(NotExported) => "not_exported",
    }
    .into()
}
fn digest(hex: &str) -> Digest {
    assert_eq!(hex.len(), 64);
    std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
}
fn main() {
    let mut current = Index::new(
        [1; 32],
        Limits {
            modules: 256,
            facts: 5000,
        },
    );
    let mut previous = BTreeMap::<Key, Module>::new();
    let mut next = BTreeMap::<Key, Module>::new();
    for raw in io::stdin().lock().lines() {
        let line = raw.unwrap();
        let f: Vec<_> = line.split('\t').collect();
        match f.as_slice() {
            ["M", path, common, sha] => {
                let key = (!common.is_empty()).then(|| Key::from(*common));
                assert!(next
                    .insert(
                        Key::from(*path),
                        Module {
                            common: key,
                            digest: digest(sha),
                            definitions: BTreeMap::new(),
                            dynamic: vec![],
                            sites: vec![]
                        }
                    )
                    .is_none());
            }
            ["D", path, name, line, exported] => next.get_mut(*path).unwrap().declare(
                Key::from(*name),
                Declaration {
                    line: line.parse().unwrap(),
                    exported: *exported == "1",
                },
            ),
            ["C", path, site, receiver, name] => {
                let (line, column) = site.split_once(':').unwrap();
                let target = match *receiver {
                    "?" => Target::Computed,
                    "" => Target::Direct(Key::from(*name)),
                    r => Target::Qualified {
                        receiver: r.into(),
                        name: Key::from(*name),
                    },
                };
                next.get_mut(*path).unwrap().sites.push(Call {
                    line: line.parse().unwrap(),
                    column: column.parse().unwrap(),
                    target,
                });
            }
            ["END"] => {
                let mut delta = Changes::new();
                for path in previous.keys() {
                    if !next.contains_key(path) {
                        delta.insert(path.clone(), None);
                    }
                }
                for (path, m) in &next {
                    if previous.get(path) != Some(m) {
                        delta.insert(path.clone(), Some(m.clone()));
                    }
                }
                let update = current.apply(current.revision(), delta, || true).unwrap();
                println!("GEN\t{}\t{}", update.revision.generation, update.rebound);
                for path in previous.keys().chain(next.keys()) {
                    assert_eq!(
                        current
                            .lookup(update.revision, path)
                            .unwrap()
                            .map(|(m, _)| m),
                        next.get(path)
                    );
                }
                for path in next.keys() {
                    let (source, answers) = current.lookup(update.revision, path).unwrap().unwrap();
                    assert_eq!(answers.len(), source.sites.len());
                    for (site, binding) in source.sites.iter().zip(answers) {
                        if let Ok(s) = binding {
                            assert_eq!(s.digest, next[&s.module].digest);
                        }
                        println!(
                            "{}:{}:{}\t{}",
                            path,
                            site.line,
                            site.column,
                            result(binding)
                        );
                    }
                }
                previous = std::mem::take(&mut next);
            }
            _ => panic!("bad test fixture"),
        }
    }
    assert!(next.is_empty());
}
