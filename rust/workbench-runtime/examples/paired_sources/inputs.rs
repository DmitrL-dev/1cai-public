//! Fresh processes for the same owned snapshot. The two-read case is
//! timed as a sequence, using the maximum of its two child RSS values.
use super::{digest, fs, hex, json, measure, summarize, Engine, Path, STANDARD, TRIALS};

pub(super) fn run(args: Vec<String>, prior: (String, String, String)) {
    let [python, launcher, registry, library, hash, project, snapshot, module, cache]: [String; 9] =
        args.try_into().unwrap();
    assert_eq!(hex(digest(&fs::read(&library).unwrap())), hash);
    assert!(Path::new(&registry).is_absolute() && Path::new(&cache).is_absolute());
    let paths = ["before", "ordinary", "separate", "joint"];
    let caches = paths.map(|p| {
        let dest = Path::new(&cache).join(p);
        let mut options = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            options.mode(0o700);
        }
        options.create(&dest).unwrap();
        dest
    });
    let mut samples = Vec::new();
    let mut expected = None;
    let mut verified = None;
    for trial in 0..TRIALS {
        for ordinal in 0..paths.len() {
            let i = if trial % 2 == 0 {
                ordinal
            } else {
                paths.len() - 1 - ordinal
            };
            let path = paths[i];
            let (entry, lib, sha) = if i == 0 {
                (&prior.0, &prior.1, &prior.2)
            } else {
                (&launcher, &library, &hash)
            };
            let common = [
                "--registry",
                registry.as_str(),
                "--project",
                &project,
                "--snapshot",
                &snapshot,
                "--semantic-module",
                lib,
                "--semantic-sha256",
                sha,
                "--semantic-cache",
                caches[i].to_str().unwrap(),
                "--path",
                &module,
            ];
            let extra: &[&str] = if path == "joint" {
                &["--verify-inputs"]
            } else {
                &[]
            };
            let (mut us, mut rss, mut envelope) =
                measure(&python, entry, "module-source", &common, extra);
            let mut page = envelope["module_source"].take();
            let source = page.as_object_mut().unwrap().remove("source").unwrap();
            let bytes = STANDARD.decode(source["data"].as_str().unwrap()).unwrap();
            assert_eq!(source["size_bytes"], bytes.len());
            assert!(
                page["identity"]["sha256"] == hex(digest(&bytes))
                    && source["raw_sha256"] == page["identity"]["sha256"]
            );
            assert!(page["identity"]["path"] == module && page["snapshot"] == snapshot);
            let mut proof = page.as_object_mut().unwrap().remove("verification");
            assert_eq!(proof.is_some(), path == "joint");
            if path == "separate" {
                let (query_us, query_rss, mut response) = measure(
                    &python,
                    entry,
                    "semantic-query",
                    &common,
                    &["--query", "inputs"],
                );
                let query = &mut response["semantic"];
                proof = query.as_object_mut().unwrap().remove("verification");
                assert!(*query == page);
                us += query_us;
                rss = rss.max(query_rss);
            }
            assert!(expected.get_or_insert_with(|| page.clone()) == &page);
            if matches!(path, "joint" | "separate") {
                let receipt = proof.unwrap();
                assert!(
                    receipt["source_set_id"] == page["source_set"]["source_set_id"]
                        && receipt["module_bytes"] == bytes.len()
                        && receipt["files"] == page["source_set"]["files"]
                        && receipt["live_verified"] == false
                        && receipt["write_allowed"] == false
                );
                assert!(verified.get_or_insert_with(|| receipt.clone()) == &receipt);
            }
            samples.push(
                json!({"trial":trial,"path":path,"elapsed_us":us,"peak_rss_bytes":rss,
                "processes":if path=="separate" {2} else {1}}),
            );
        }
    }
    println!(
        "{}",
        json!({"schema":1,"method":"retained-inputs-posix-v1","installed":false,
        "module_sha256":hash,"prior_module_sha256":prior.2,"snapshot":snapshot,"verification":verified,
        "samples":samples,"medians":summarize(&samples,&paths)})
    );
}
