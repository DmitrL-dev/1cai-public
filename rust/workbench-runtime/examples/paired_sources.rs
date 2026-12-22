//! Compare source-read with source-batch or metadata-search with indexed search.
//! Inputs are an owned synthetic fixture and the caller's trusted CLI.
//! The surrounding verification process owns and bounds the entire group.
#![forbid(unsafe_code)]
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
    let metadata = args.first().is_some_and(|s| s == "--metadata");
    if metadata {
        args.remove(0);
    }
    let [python, launcher, registry, identity, library, hash, requested]: [String; 7] =
        args.try_into().unwrap();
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
        return metadata_pairs(&python, &launcher, &common, &library, &hash, &input);
    }
    let refs = input.as_array().unwrap();
    assert!((2..=32).contains(&refs.len()) && refs.iter().all(|r| &r["snapshot"] == pin));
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
                        &common,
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
    println!(
        "{}",
        json!({"schema":1,"files":refs.len(),"total_bytes":bytes,"installed":launcher=="installed",
        "module_sha256":hash,"snapshot":snapshot,"identical_rows":true,"samples":samples,"medians":medians,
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
) {
    let snapshot = &input["snapshot"]["snapshot_id"];
    let term = input["term"].as_str().unwrap();
    let scans = input["candidates"].as_u64().unwrap();
    let cache = Path::new(input["cache"].as_str().unwrap());
    assert!(cache.is_absolute() && scans > 0 && cache.symlink_metadata().unwrap().is_dir());
    let mut samples = vec![];
    let mut oracle = None;
    let paths = ["before", "cold", "reopen"];
    for trial in 0..TRIALS {
        let dir = cache.join(format!("trial-{trial}"));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir).unwrap();
        for mode in if trial % 2 == 0 { [0, 1, 2] } else { [1, 2, 0] } {
            let (elapsed, rss, mut payload) = if mode == 0 {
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
            let result = if mode == 0 {
                assert!(payload["snapshot"] == input["snapshot"] && payload["truncated"] == false);
                payload
            } else {
                let page = payload["semantic"].take();
                let expected = if mode == 1 { scans } else { 0 };
                assert!(
                    &page["snapshot"] == snapshot
                        && page["scope"] == hex(scope(common[1], common[3]))
                        && page["profile"] == "metadata-descriptors-v1"
                        && page["next_offset"].is_null()
                        && page["scanned"] == expected
                        && page["reused"] == scans - expected
                );
                page
            };
            let rows = metadata_rows(&result, input, mode != 0);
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
    println!(
        "{}",
        json!({"schema":1,"installed":launcher=="installed","module_sha256":hash,"snapshot":snapshot,
        "candidates":scans,"matches":input["matches"],"identical_rows":true,"samples":samples,
        "medians":summarize(&samples,&paths),
        "method":"alternating order, new index per trial, fresh CLI, wall time including /usr/bin/time, process peak RSS"})
    );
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
