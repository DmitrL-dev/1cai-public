//! Compare source-read with source-batch or metadata-search with indexed search.
//! Inputs are an owned synthetic fixture and the caller's trusted CLI.
//! The surrounding verification process owns and bounds the entire group.
#![forbid(unsafe_code)]
#[path = "paired_sources/access.rs"]
mod access;
#[path = "support/breakpoint_probe.rs"]
mod breakpoint_probe;
#[path = "paired_sources/capture.rs"]
mod capture;
#[path = "paired_sources/compile.rs"]
mod compile;
#[path = "support/fixture_history.rs"]
mod fixture_history;
#[path = "paired_sources/git.rs"]
mod git;
#[path = "paired_sources/inputs.rs"]
mod inputs;
#[path = "paired_sources/peer.rs"]
mod peer;
#[path = "paired_sources/preview.rs"]
mod preview;
#[path = "support/preview_fixture.rs"]
mod preview_fixture;
#[path = "support/preview_module.rs"]
mod preview_module;
#[path = "paired_sources/saved_expense.rs"]
mod saved_expense;
#[path = "support/verified_inputs.rs"]
mod verified_inputs;
use base64::{engine::general_purpose::STANDARD, Engine};
use rentgen_workbench_runtime::{
    digest,
    semantic::{hex, scope},
};
use serde_json::{json, Value};
use std::{
    env, fs,
    path::Path,
    process::{Command, Stdio},
    time::Instant,
};

const TRIALS: usize = 6;

fn peak(stderr: &str, mac: bool) -> Option<u64> {
    if mac {
        let mut lines = stderr.lines();
        if !lines.next()?.ends_with(" sys") {
            return None;
        }
        lines
            .next()?
            .strip_suffix("maximum resident set size")?
            .trim()
            .parse()
            .ok()
    } else {
        stderr
            .strip_prefix("rss_kib=")?
            .trim()
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    }
}

fn measure(
    python: &str,
    launcher: &str,
    command: &str,
    common: &[&str],
    extra: &[&str],
) -> (u128, u64, Value) {
    let mac = cfg!(target_os = "macos");
    let time_args = if mac {
        vec!["-l"]
    } else {
        vec!["-f", "rss_kib=%M"]
    };
    let mut process = Command::new("/usr/bin/time");
    process
        .args(time_args)
        .arg(python)
        .args(["-I", "-B", "-X", "utf8"]);
    if launcher == "installed" {
        process.args(["-m", "rentgen_core"]);
    } else {
        assert!(mac && Path::new(launcher).is_absolute());
        process.arg(launcher);
    }
    process
        .arg(command)
        .args(common)
        .args(extra)
        .stdin(Stdio::null());
    let start = Instant::now();
    let result = process.output().unwrap();
    let us = start.elapsed().as_micros();
    assert!(
        result.status.success() && result.stdout.len() <= 2097153,
        "CLI failed: {command}"
    );
    let rss =
        peak(std::str::from_utf8(&result.stderr).unwrap(), mac).expect("Expected process RSS");
    assert!(rss > 0 && us > 0);
    let mut envelope: Value =
        serde_json::from_slice(&result.stdout).expect("Expected CLI envelope");
    assert!(envelope["result"].is_object() && envelope.get("error").is_none());
    (us, rss, envelope["result"].take())
}

fn main() {
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|s| s == "--installed-peers") {
        args.remove(0);
        return peer::run(args);
    }
    if args.first().is_some_and(|s| s == "--saved-expense") {
        args.remove(0);
        return saved_expense::prepare(args);
    }
    let previous = if args.first().is_some_and(|s| s == "--sessions") {
        args.remove(0);
        let [entry, module, sha]: [String; 3] =
            args.drain(..3).collect::<Vec<_>>().try_into().unwrap();
        assert!(cfg!(target_os = "macos") && Path::new(&entry).is_absolute());
        assert_eq!(hex(digest(&fs::read(&module).unwrap())), sha);
        Some((entry, module, sha))
    } else {
        None
    };
    if args.first().is_some_and(|s| s == "--compile-checks") {
        args.remove(0);
        return compile::run(args, previous.expect("Expected --sessions baseline"));
    }
    if args.first().is_some_and(|s| s == "--input-checks") {
        args.remove(0);
        return inputs::run(args, previous.expect("Expected --sessions baseline"));
    }
    let bindings = args.first().is_some_and(|s| s == "--preview-bindings");
    if bindings || args.first().is_some_and(|s| s == "--preview") {
        assert!(!bindings || previous.is_some());
        args.remove(0);
        return preview::run(args, previous, None, bindings, None);
    }
    let with_git = args.first().is_some_and(|s| s == "--preview-installed-git");
    if with_git || args.first().is_some_and(|s| s == "--preview-installed") {
        assert!(previous.is_none());
        args.remove(0);
        let git = with_git.then(|| args.split_off(6).try_into().unwrap());
        let [python, library, hash, root, scanner, scanner_sha]: [String; 6] =
            args.try_into().unwrap();
        assert_eq!(hex(digest(&fs::read(&library).unwrap())), hash);
        let current = capture::prepare(&python, Path::new(&root), &scanner, &scanner_sha, with_git);
        assert_eq!(git.is_some(), current.is_some());
        return preview::run(
            vec![python, "installed".into(), library, hash, root],
            None,
            Some(scanner_sha),
            false,
            git.zip(current),
        );
    }
    let metadata = args.first().is_some_and(|s| s == "--metadata");
    let pinned = args.first().is_some_and(|s| s == "--pinned-reads");
    assert!(previous.is_none() || metadata);
    if metadata || pinned {
        args.remove(0);
    }
    let [python, launcher, registry, identity, library, hash, requested]: [String; 7] =
        args.try_into().unwrap();
    assert!(!pinned || (cfg!(target_os = "linux") && launcher == "installed"));
    assert!(matches!(env::consts::OS, "linux" | "macos"));
    assert!(Path::new(&python).is_absolute() && Path::new(&registry).is_absolute());
    assert_eq!(hex(digest(&fs::read(&library).unwrap())), hash);
    let input: Value = serde_json::from_str(&requested).unwrap();
    let pin = if metadata {
        &input["snapshot"]
    } else {
        &input[0]["snapshot"]
    };
    let project = pin["project_id"].as_str().unwrap();
    let snapshot = pin["snapshot_id"].as_str().unwrap();
    let mut common = vec![
        "--registry",
        &registry,
        "--project",
        project,
        "--snapshot",
        snapshot,
    ];
    if launcher == "installed" {
        common.extend(["--identity-profile", &identity]);
    }
    if metadata {
        return metadata_pairs(
            &python, &launcher, &common, &library, &hash, &input, previous,
        );
    }
    let refs = input.as_array().unwrap();
    assert!((2..=32).contains(&refs.len()) && refs.iter().all(|r| &r["snapshot"] == pin));
    let mut individual = common.clone();
    if pinned {
        individual.extend([
            "--semantic-module",
            library.as_str(),
            "--semantic-sha256",
            hash.as_str(),
        ]);
    }
    let mut oracle = None;
    let mut samples = Vec::with_capacity(TRIALS * 2);
    let mut bytes = 0;
    for trial in 0..TRIALS {
        for kind in [trial % 2, 1 - trial % 2] {
            let (mut elapsed, mut rss) = (0, 0);
            let rows = if kind == 0 {
                let mut results = Vec::new();
                for r in refs {
                    let (us, peak, row) = measure(
                        &python,
                        &launcher,
                        "source-read",
                        &individual,
                        &[
                            "--layer",
                            r["layer_id"].as_str().unwrap(),
                            "--path",
                            r["relative_path"].as_str().unwrap(),
                            "--base64",
                        ],
                    );
                    elapsed += us;
                    rss = rss.max(peak);
                    results.push(row);
                }
                Value::Array(results)
            } else {
                let (us, peak, mut result) = measure(
                    &python,
                    &launcher,
                    "source-batch",
                    &common,
                    &[
                        "--semantic-module",
                        &library,
                        "--semantic-sha256",
                        &hash,
                        "--refs",
                        &requested,
                    ],
                );
                elapsed = us;
                rss = peak;
                let page = &mut result["source_batch"];
                assert!(
                    page["scope"] == hex(scope(&registry, project)) && page["snapshot"] == snapshot
                );
                assert_eq!(page["total_bytes"], bytes);
                page["sources"].take()
            };
            if let Some(expected) = &oracle {
                assert!(&rows == expected, "Rows differ");
            } else {
                assert_eq!(rows.as_array().unwrap().len(), refs.len());
                for (r, row) in refs.iter().zip(rows.as_array().unwrap()) {
                    let raw = STANDARD.decode(row["data"].as_str().unwrap()).unwrap();
                    assert!(
                        row["ref"] == *r
                            && row["encoding"] == "base64"
                            && row["size_bytes"] == raw.len()
                            && row["raw_sha256"] == hex(digest(&raw))
                            && row["raw_sha256"] == r["raw_sha256"]
                    );
                    bytes += raw.len();
                }
                oracle = Some(rows);
            }
            samples.push(
                json!({"trial":trial,"path":(["before","after"][kind]),"elapsed_us":elapsed,
                "peak_rss_bytes":rss,"processes":if kind==0 {refs.len()}else{1}}),
            );
        }
    }
    let medians = summarize(&samples, &["before", "after"]);
    let rows = hex(digest(&serde_json::to_vec(&oracle.unwrap()).unwrap()));
    assert_eq!(hex(digest(&fs::read(&library).unwrap())), hash);
    println!(
        "{}",
        json!({"schema":1,"files":refs.len(),"total_bytes":bytes,"installed":launcher=="installed",
        "module_sha256":hash,"snapshot":snapshot,"identical_rows":true,"samples":samples,"medians":medians,
        "individual_pinned":pinned,"rows_sha256":rows,
        "method":"alternating order, fresh CLI, sum wall times including /usr/bin/time, max process RSS across sequential calls"})
    );
}

fn summarize(samples: &[Value], paths: &[&str]) -> Value {
    let mut medians = json!({});
    for &path in paths {
        for field in ["elapsed_us", "peak_rss_bytes"] {
            let mut values: Vec<_> = samples
                .iter()
                .filter(|r| r["path"] == path)
                .map(|r| r[field].as_u64().unwrap())
                .collect();
            values.sort_unstable();
            assert_eq!(values.len(), TRIALS);
            medians[path][field] = json!(values[TRIALS / 2 - 1].midpoint(values[TRIALS / 2]));
        }
    }
    medians
}

fn metadata_rows(result: &Value, input: &Value, indexed: bool) -> Vec<Value> {
    let pin = &input["snapshot"];
    assert!(
        result["total_matches"] == input["matches"]
            && result["completeness"] == "supported_layer_inventory"
    );
    let rows = result[if indexed { "rows" } else { "objects" }]
        .as_array()
        .unwrap();
    assert!(input["matches"] == rows.len() && !rows.is_empty());
    rows.iter()
        .map(|row| {
            let (path, sha) = if indexed {
                (row["path"].as_str().unwrap().to_owned(), &row["sha256"])
            } else {
                let source = &row["source_ref"];
                assert!(&source["snapshot"] == pin);
                (
                    format!(
                        "{}/{}",
                        source["layer_id"].as_str().unwrap(),
                        source["relative_path"].as_str().unwrap()
                    ),
                    &source["raw_sha256"],
                )
            };
            json!([
                path,
                sha,
                row["name"],
                row["type"],
                row["synonym"],
                row["observed_uuid"],
                row["uuid_status"],
                row["matched_field"]
            ])
        })
        .collect()
}

fn metadata_pairs(
    python: &str,
    launcher: &str,
    common: &[&str],
    library: &str,
    hash: &str,
    input: &Value,
    previous: Option<(String, String, String)>,
) {
    let snapshot = &input["snapshot"]["snapshot_id"];
    let term = input["term"].as_str().unwrap();
    let scans = input["candidates"].as_u64().unwrap();
    let cache = Path::new(input["cache"].as_str().unwrap());
    assert!(cache.is_absolute() && scans > 0 && cache.symlink_metadata().unwrap().is_dir());
    let mut samples = vec![];
    let mut oracle = None;
    let paths: &[&str] = if previous.is_some() {
        assert_ne!(launcher, "installed");
        &["before_cold", "before_reopen", "after_cold", "after_reopen"]
    } else {
        &["before", "cold", "reopen"]
    };
    let mut image_digest = None;
    for trial in 0..TRIALS {
        let dir = cache.join(format!("trial-{trial}"));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir).unwrap();
        let pre_dir = dir.join("before");
        let post_dir = dir.join("after");
        let order: &[usize] = match (previous.is_some(), trial % 2) {
            (true, n) => {
                builder.create(&pre_dir).unwrap();
                builder.create(&post_dir).unwrap();
                if n == 0 {
                    &[0, 1, 2, 3]
                } else {
                    &[2, 3, 0, 1]
                }
            }
            (_, 0) => &[0, 1, 2],
            _ => &[1, 2, 0],
        };
        for &mode in order {
            let (launcher, library, hash, dir, indexed, cold) = match previous.as_ref() {
                Some((entry, module, sha)) if mode < 2 => (
                    entry.as_str(),
                    module.as_str(),
                    sha.as_str(),
                    &pre_dir,
                    true,
                    mode == 0,
                ),
                Some(_) => (launcher, library, hash, &post_dir, true, mode == 2),
                None => (launcher, library, hash, &dir, mode != 0, mode == 1),
            };
            let (elapsed, rss, mut payload) = if !indexed {
                measure(
                    python,
                    launcher,
                    "metadata-search",
                    common,
                    &["--query", term, "--limit", "200"],
                )
            } else {
                measure(
                    python,
                    launcher,
                    "semantic-query",
                    common,
                    &[
                        "--query",
                        "metadata",
                        "--name",
                        term,
                        "--semantic-module",
                        library,
                        "--semantic-sha256",
                        hash,
                        "--semantic-cache",
                        dir.to_str().unwrap(),
                    ],
                )
            };
            let result = if !indexed {
                assert!(payload["snapshot"] == input["snapshot"] && payload["truncated"] == false);
                payload
            } else {
                let page = payload["semantic"].take();
                let expected = if cold { scans } else { 0 };
                assert!(
                    &page["snapshot"] == snapshot
                        && page["scope"] == hex(scope(common[1], common[3]))
                        && page["profile"] == "metadata-descriptors-v1"
                        && page["next_offset"].is_null()
                        && page["scanned"] == expected
                        && page["reused"] == scans - expected
                );
                if previous.is_some() {
                    let files: Vec<_> = fs::read_dir(dir)
                        .unwrap()
                        .map(|r| r.unwrap().path())
                        .filter(|p| p.extension().is_some_and(|ext| ext == "rgs"))
                        .collect();
                    assert_eq!(files.len(), 1);
                    let sha = hex(digest(&fs::read(&files[0]).unwrap()));
                    assert_eq!(&sha, image_digest.get_or_insert_with(|| sha.clone()));
                }
                page
            };
            let rows = metadata_rows(&result, input, indexed);
            if let Some(ref prior) = oracle {
                assert!(&rows == prior, "Metadata or SourceRef differs");
            } else {
                oracle = Some(rows);
            }
            samples.push(
                json!({"trial":trial,"path":paths[mode],"elapsed_us":elapsed,"peak_rss_bytes":rss}),
            );
        }
    }
    let mut receipt = json!({"schema":1,"installed":launcher=="installed","module_sha256":hash,"snapshot":snapshot,
        "candidates":scans,"matches":input["matches"],"identical_rows":true,"samples":samples,
        "medians":summarize(&samples,paths),
        "method":"alternating order, new index per trial, fresh CLI, wall time including /usr/bin/time, process peak RSS"});
    if let Some((_, _, prior_hash)) = previous {
        receipt["previous_module_sha256"] = json!(prior_hash);
        receipt["image_sha256"] = json!(image_digest.unwrap());
    }
    println!("{}", receipt);
}

#[test]
fn peak_is_in_bytes_and_extra_diagnostics_do_not_qualify() {
    assert_eq!(peak("rss_kib=42\n", false), Some(42 * 1024));
    assert_eq!(
        peak(
            "  1 real 2 user 3 sys\n   42  maximum resident set size\n",
            true
        ),
        Some(42)
    );
    assert_eq!(peak("error\nrss_kib=42\n", false), None);
    assert_eq!(peak("rss_kib=18446744073709551615\n", false), None);
}
