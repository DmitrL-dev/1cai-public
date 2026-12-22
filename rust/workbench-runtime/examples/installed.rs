//! Paired measurements over the same installed Core, real Windows Jobs and
//! two snapshots from the accepted editor fixture. Never export raw replies.
use rentgen_workbench_runtime::{digest, semantic::hex};
use serde_json::{json, Value};
use std::{env, fs, io::Write, path::Path, process::Command};

const BASE: &str = "0c6b93de5460d09c6f360a07fa024a07030e7012";
const TARGET: &str = "base/Documents/Order/Forms/Item/Ext/Form/Module.bsl";
const TRIALS: usize = 6;
const CASES: [&str; 4] = ["cold", "reopen", "delta", "reopen_delta"];

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}
fn sha(path: &Path) -> String {
    hex(digest(&fs::read(path).unwrap()))
}
fn field<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap()
}
fn median(values: impl Iterator<Item = u64>) -> u64 {
    let mut sorted = values.collect::<Vec<_>>();
    assert_eq!(sorted.len(), TRIALS);
    sorted.sort_unstable();
    (sorted[TRIALS / 2 - 1] + sorted[TRIALS / 2]) / 2
}
fn validate(reply: &Value, snapshot: &str, scanned: u64, expected_sha: &str) -> bool {
    reply["snapshot"] == snapshot
        && reply["scanned"] == scanned
        && reply["reused"] == 7 - scanned
        && reply["counts"]["modules"] == 4
        && reply["counts"]["linked"] == 3
        && reply["rows"].as_array().is_some_and(|r| r.len() == 1)
        && reply["rows"][0]["kind"] == "handler"
        && reply["rows"][0]["module"] == TARGET
        && reply["rows"][0]["module_sha256"] == expected_sha
        && reply["rows"][0]["path"] == "base/Documents/Order/Forms/Item/Ext/Form.xml"
}

fn main() {
    let [root, old, base, commit]: [String; 4] =
        env::args().skip(1).collect::<Vec<_>>().try_into().unwrap();
    assert_eq!(base, BASE);
    let root = Path::new(&root);
    let probe = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/verification/editor_workbench/semantic_probe.py");
    let receipt = read(&root.join("evidence/acceptance.json"));
    assert!(
        receipt["source_commit"] == commit
            && receipt["accepted"] == true
            && receipt["exact_source_and_installed_bytes_verified"] == true
            && receipt["phases"]["first"]["semantic_cold"] == true
            && receipt["phases"]["restart"]["semantic_reopen"] == true
            && receipt["phases"]["restart"]["semantic_delta"] == true
    );
    let profile = read(&root.join("profile/profile.json"));
    let scenario = read(&root.join("profile/scenario.json"));
    let pair = read(&root.join("profile/phase1-handoff.json"));
    let (first, second) = (
        field(&pair["snapshot"], "snapshot_id"),
        field(&pair["newer_head"]["snapshot"], "snapshot_id"),
    );
    let (original, changed) = (
        field(&scenario, "original_sha256"),
        field(&pair, "current_source_sha256"),
    );
    assert!(first != second && original != changed);
    let (python, registry, project) = (
        field(&profile, "python"),
        field(&profile, "registry"),
        field(&profile, "project_id"),
    );
    let native = &profile["semantic"];
    let (library, hash) = (field(native, "module"), field(native, "sha256"));
    assert_eq!(sha(Path::new(library)), hash);
    assert!(receipt["artifact_bindings"]["semantic_module_sha256"] == hash);
    let launcher = |action: &str, args: &[&str]| {
        let output = Command::new(python)
            .current_dir(root)
            .args(["-I", "-B", "-X", "utf8"])
            .arg(&probe)
            .arg(action)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "Installed {action} failed, exit {:?}",
            output.status.code()
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let options = [
        "--registry",
        registry,
        "--semantic-module",
        library,
        "--semantic-sha256",
        hash,
        "--semantic-cache",
    ];
    let work = root.join("semantic-pairs");
    fs::create_dir(&work).unwrap();
    let mut samples = Vec::new();
    let mut answers = Vec::new();
    for trial in 0..TRIALS {
        let dirs = [
            work.join(format!("before-{trial}")),
            work.join(format!("after-{trial}")),
        ];
        for dir in &dirs {
            fs::create_dir(dir).unwrap();
        }
        for (i, (pin, scan, target)) in [
            (first, 7, original),
            (first, 0, original),
            (second, 1, changed),
            (second, 0, changed),
        ]
        .into_iter()
        .enumerate()
        {
            let mut matched: Option<(Value, String)> = None;
            for kind in [trial % 2, 1 - trial % 2] {
                let dir = dirs[kind].to_str().unwrap();
                let mut args = vec![
                    &*old,
                    python,
                    registry,
                    project,
                    pin,
                    dir,
                    "0",
                    "references",
                    TARGET,
                    "Probe",
                ];
                if kind == 1 {
                    args = vec![
                        python,
                        "-I",
                        "-B",
                        "-X",
                        "utf8",
                        "-m",
                        "rentgen_core",
                        "semantic-query",
                        "--project",
                        project,
                        "--snapshot",
                        pin,
                        "--query",
                        "references",
                        "--path",
                        TARGET,
                        "--name",
                        "Probe",
                    ];
                    args.extend(options);
                    args.push(dir);
                }
                let measured = launcher("measure", &args);
                let reply = if kind == 0 {
                    &measured["payload"]
                } else {
                    &measured["payload"]["result"]["semantic"]
                };
                assert!(
                    validate(reply, pin, scan, target),
                    "Bad reply trial={trial} case={i} path={kind}"
                );
                let processes = measured["processes"].as_u64().unwrap();
                assert!(if kind == 0 {
                    processes >= 4 + scan
                } else {
                    processes == 1
                });
                let image = sha(&dirs[kind].join(format!("{}.rgs", field(reply, "scope"))));
                if let Some((previous, previous_image)) = matched.take() {
                    assert!(
                        reply == &previous && image == previous_image,
                        "Different results or images"
                    );
                } else {
                    matched = Some((reply.clone(), image));
                }
                if trial == 0 && kind == 1 {
                    answers.push(reply.clone());
                }
                let us = measured["elapsed_us"].as_u64().unwrap();
                let peak = measured["peak_job_bytes"].as_u64().unwrap();
                assert!(us > 0 && peak > 0);
                samples.push(
                    json!({"trial":trial, "path": (["before","after"][kind]),"case":CASES[i],
                    "elapsed_us":us,"peak_job_bytes":peak,"processes":processes,"scanned":scan}),
                );
            }
        }
    }
    let mut sdk = vec![project, second, TARGET];
    sdk.extend(options);
    sdk.push(field(native, "cache"));
    assert!(
        launcher("sdk", &sdk) == answers[3],
        "Installed SDK did not reuse the editor's last snapshot"
    );
    let mut medians = json!({});
    for case in CASES {
        for path in ["before", "after"] {
            let rows = samples
                .iter()
                .filter(|m| m["case"] == case && m["path"] == path);
            for key in ["elapsed_us", "peak_job_bytes", "processes"] {
                medians[case][path][key] =
                    json!(median(rows.clone().map(|r| r[key].as_u64().unwrap())));
            }
        }
    }
    println!("{medians}");
    let report = json!({"schema":1,"source_commit":commit,"baseline_commit":BASE,
        "baseline_exe_sha256":sha(Path::new(&old)),"semantic_module_sha256":hash,
        "wheel_sha256":receipt["artifact_bindings"]["wheel_sha256"],
        "scope":"installed Windows CPython, four modules and three forms, page of references, shared OS cache",
        "measurement":"process creation to exit, peak Windows Job committed bytes over full tree, alternating order",
        "identical_results_and_images":true,"installed_mcp_reopened_editor_index":true,
        "medians":medians,"samples":samples});
    let mut output = fs::File::create_new(root.join("evidence/semantic.json")).unwrap();
    output
        .write_all(&serde_json::to_vec_pretty(&report).unwrap())
        .unwrap();
}

#[test]
fn refuses_stale_target_or_missing_event() {
    let mut reply = json!({"snapshot":"selected","scanned":1,"reused":6,
        "counts":{"modules":4,"linked":3},"rows":[{"kind":"handler","module":TARGET,
        "path":"base/Documents/Order/Forms/Item/Ext/Form.xml","module_sha256":"changed"}]});
    assert!(validate(&reply, "selected", 1, "changed"));
    assert!(!validate(&reply, "selected", 1, "old"));
    reply["rows"] = json!([]);
    assert!(!validate(&reply, "selected", 1, "changed"));
    assert_eq!(median([6, 1, 4, 2, 8, 9].into_iter()), 5);
}
