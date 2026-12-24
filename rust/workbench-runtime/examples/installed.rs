//! Paired measurements over the same installed Core, real Windows Jobs and
//! two snapshots from the accepted editor fixture. Never export raw replies.
use base64::{engine::general_purpose::STANDARD, Engine};
use rentgen_workbench_runtime::{
    digest,
    semantic::{hex, scope},
};
use serde_json::{json, Value};
use std::{env, fs, io::Write, path::Path, process::Command};

#[path = "support/breakpoint_probe.rs"]
mod breakpoint_probe;
#[path = "support/compile_replay.rs"]
mod compile_replay;
#[cfg(test)]
#[path = "support/corpus.rs"]
mod corpus;
#[path = "support/git_replay.rs"]
mod git_replay;
#[path = "support/measurements.rs"]
mod measurements;
#[path = "support/verified_inputs.rs"]
mod verified_inputs;
use measurements::{medians, session_counts_valid, BASE, CASES, TRIALS};
const TARGET: &str = "base/Documents/Order/Forms/Item/Ext/Form/Module.bsl";

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}
fn sha(path: &Path) -> String {
    hex(digest(&fs::read(path).unwrap()))
}
fn field<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap()
}
fn count_session(
    launcher: &impl Fn(&str, &[&str]) -> Value,
    args: &[&str],
    case: &str,
    expected: &Value,
    counts: &mut Value,
) {
    assert_eq!(args[6], "rentgen_core");
    let check = launcher("count", &args[7..]);
    assert!(
        &check["result"] == expected,
        "Instrumented output differs for {case}"
    );
    counts[case] = check["counts"].clone();
    eprintln!("Verified calls {case}: {}", counts[case]);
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

// The Windows fixture has the same form in two layers. Only the extension
// has an event whose corresponding procedure is commented out.
fn unlinked_proof(page: &Value, snapshot: &str, expected_scope: &str) -> Option<Value> {
    let [row] = page["rows"].as_array()?.as_slice() else {
        return None;
    };
    let form = b"<Form><Events><Event name=\"OnOpen\">Other</Event>\r\n<Event name=\"OnClose\">Withdrawn</Event></Events></Form>";
    let module = b"// Owned form event\r\nProcedure Other() Export\r\n    Value = 1;\r\nEndProcedure\r\n// Procedure Withdrawn()\r\n";
    let verified = page["snapshot"] == snapshot
        && page["scope"] == expected_scope
        && page["profile"] == "bsl-lexical-forms-v1"
        && page["scanned"] == 0
        && page["reused"] == 7
        && page.get("next_offset") == Some(&Value::Null)
        && page["counts"]["handlers"] == 4
        && page["counts"]["linked"] == 3
        && row["kind"] == "handler"
        && row["name"] == "Withdrawn"
        && row["path"] == "addon/Documents/Order/Forms/Item/Ext/Form.xml"
        && row["owner"] == "addon/Documents/Order.xml"
        && row["module"] == "addon/Documents/Order/Forms/Item/Ext/Form/Module.bsl"
        && row["sha256"] == hex(digest(form))
        && row["module_sha256"] == hex(digest(module))
        && row["unresolved"] == "FORM_HANDLER_NOT_FOUND"
        && row["evidence"] == "COMMENTED_DECLARATION"
        && row["event_ordinal"] == 2
        && row["form_line"] == 2
        && row["hint_line"] == 5
        && row.get("line") == Some(&Value::Null);
    verified.then(||json!({"form_sha256":row["sha256"],"module_sha256":row["module_sha256"],
            "event_ordinal":row["event_ordinal"],"form_line":row["form_line"],"hint_line":row["hint_line"],
            "evidence":row["evidence"],"line":row["line"]}))
}

fn check_rows(rows: &Value, refs: &[Value]) -> Option<usize> {
    let rows = rows.as_array()?;
    if rows.len() != refs.len() {
        return None;
    }
    let mut total = 0;
    for (row, r) in rows.iter().zip(refs) {
        let bytes = STANDARD.decode(row["data"].as_str()?).ok()?;
        if row["ref"] != *r
            || row["encoding"] != "base64"
            || row["size_bytes"] != bytes.len()
            || row["raw_sha256"] != r["raw_sha256"]
            || r["raw_sha256"] != hex(digest(&bytes))
        {
            return None;
        }
        total += bytes.len();
    }
    Some(total)
}

fn source_pairs(
    profile: &Value,
    scenario: &Value,
    samples: &mut Vec<Value>,
    counts: &mut Value,
    launcher: &impl Fn(&str, &[&str]) -> Value,
) {
    let (python, registry, project) = (
        field(profile, "python"),
        field(profile, "registry"),
        field(profile, "project_id"),
    );
    let pin = field(&scenario["snapshot"], "snapshot_id");
    let refs = [scenario["ref"].clone(), scenario["addon_ref"].clone()];
    assert_eq!(refs[0]["layer_id"], "base");
    assert_eq!(refs[1]["layer_id"], "addon");
    assert_ne!(refs[0]["raw_sha256"], refs[1]["raw_sha256"]);
    assert!(
        refs.iter()
            .all(|r| r["snapshot"] == scenario["snapshot"]
                && r["relative_path"] == scenario["module"])
    );
    let encoded = serde_json::to_string(&refs).unwrap();
    let options = [
        "--registry",
        registry,
        "--semantic-module",
        field(&profile["semantic"], "module"),
        "--semantic-sha256",
        field(&profile["semantic"], "sha256"),
    ];
    let mut oracle = None;
    for trial in 0..TRIALS {
        for kind in [trial % 2, 1 - trial % 2] {
            let mut rows = vec![];
            let (mut us, mut peak, mut n) = (0, 0, 0);
            for r in refs.iter().take(if kind == 0 { 2 } else { 1 }) {
                let mut args = vec![
                    python,
                    "-I",
                    "-B",
                    "-X",
                    "utf8",
                    "-m",
                    "rentgen_core",
                    if kind == 0 {
                        "source-read"
                    } else {
                        "source-batch"
                    },
                    "--project",
                    project,
                    "--snapshot",
                    pin,
                ];
                if kind == 0 {
                    args.extend([
                        "--registry",
                        registry,
                        "--layer",
                        field(r, "layer_id"),
                        "--path",
                        field(r, "relative_path"),
                        "--base64",
                    ]);
                } else {
                    args.extend(options);
                    args.extend(["--refs", &encoded]);
                }
                let result = launcher("measure", &args);
                let payload = &result["payload"]["result"];
                if kind == 0 {
                    rows.push(payload.clone());
                } else {
                    let page = &payload["source_batch"];
                    assert!(
                        page["snapshot"] == pin && page["scope"] == hex(scope(registry, project))
                    );
                    let size = check_rows(&page["sources"], &refs)
                        .expect("Batch source identity or bytes differ");
                    assert_eq!(page["total_bytes"], size);
                    rows = page["sources"].as_array().unwrap().clone();
                    if trial == 0 {
                        count_session(launcher, &args, CASES[4], payload, counts);
                    }
                }
                let elapsed = result["elapsed_us"].as_u64().unwrap();
                let bytes = result["peak_job_bytes"].as_u64().unwrap();
                let processes = result["processes"].as_u64().unwrap();
                assert!(elapsed > 0 && bytes > 0 && processes > 0);
                us += elapsed;
                peak = peak.max(bytes);
                n += processes;
            }
            let rows = Value::Array(rows);
            eprintln!("Trial {trial}, two_sources, path={kind}, processes={n}");
            assert!(check_rows(&rows, &refs).is_some());
            if let Some(previous) = &oracle {
                assert!(&rows == previous, "Different source bytes");
            } else {
                oracle = Some(rows);
            }
            samples.push(
                json!({"trial":trial,"case":CASES[4],"path":(["before","after"][kind]),
                "elapsed_us":us,"peak_job_bytes":peak,"processes":n,"files":2}),
            );
        }
    }
    let mut sdk = vec![project, pin, encoded.as_str()];
    sdk.extend(options);
    let page = launcher("batch-sdk", &sdk);
    assert!(
        page["scope"] == hex(scope(registry, project))
            && page["snapshot"] == pin
            && page["sources"] == oracle.unwrap()
            && page["total_bytes"] == check_rows(&page["sources"], &refs).unwrap(),
        "MCP source bytes differ from installed reads"
    );
}

fn replay_input(page: &Value, saved: Option<(&Value, &str)>) -> Option<String> {
    Some(
        replay_revision(page, saved)?["module_input_id"]
            .as_str()?
            .to_string(),
    )
}

/// Compare two serial reads and a single bound read on the same wheel.
/// Replay the installed MCP page and the historical CLI receipt through the
/// same typed Rust comparison used in WASM. Export only the input IDs.
fn replay_revision(page: &Value, saved: Option<(&Value, &str)>) -> Option<Value> {
    let selection = replay_selection(page, saved)?;
    let bytes = serde_json::to_vec(&selection).ok()?;
    rentgen_workbench_runtime::revision::compare(&bytes, b"").ok()
}

fn replay_selection(page: &Value, saved: Option<(&Value, &str)>) -> Option<Value> {
    let row = &page["source"];
    let reference = &row["ref"];
    check_rows(&json!([row]), std::slice::from_ref(reference))?;
    let pin = page["module_input_id"].as_str()?;
    let mut selection = json!({"source_ref":reference,"identity":page["identity"],"snapshot_input_id":pin,
            "source_set":page["source_set"]});
    if let Some((saved, text)) = saved {
        let receipt = &saved["receipt"];
        let proposal = &saved["proposal"];
        let replacement = &proposal["replacement"];
        let raw = STANDARD.decode(replacement["base64"].as_str()?).ok()?;
        if receipt["source_ref"] != *reference
            || proposal["source_ref"] != *reference
            || proposal["original"]["raw_sha256"] != reference["raw_sha256"]
            || receipt["proposal_content_id"].as_str()? != proposal["content_id"]
            || raw != text.as_bytes()
            || replacement["size_bytes"] != raw.len()
            || replacement["raw_sha256"] != hex(digest(&raw))
        {
            return None;
        }
        selection["draft"] = json!({"draft_id":receipt["draft_id"],"revision":receipt["revision"],
            "operation_id":receipt["operation_id"],"sha256":replacement["raw_sha256"]});
        selection["proposal_content_id"] = receipt["proposal_content_id"].clone();
    }
    Some(selection)
}

/// Both paths reuse the already verified directory from identity-sdk.
fn module_pairs(
    profile: &Value,
    evidence: &Value,
    mut combined: Value,
    samples: &mut Vec<Value>,
    counts: &mut Value,
    launcher: &impl Fn(&str, &[&str]) -> Value,
) {
    let native = &profile["semantic"];
    assert!(native["module_source"] == true && native["module_identity"] == true);
    let (python, registry, project) = (
        field(profile, "python"),
        field(profile, "registry"),
        field(profile, "project_id"),
    );
    let pin = field(evidence, "snapshot");
    let (layer, path) = TARGET.split_once('/').unwrap();
    assert!(
        replay_revision(&combined, None).is_some(),
        "Invalid latest SDK binding"
    );
    let row = combined.as_object_mut().unwrap().remove("source").unwrap();
    assert!(&combined == evidence, "SDK descriptor evidence differs");
    let reference = json!({"snapshot":{"project_id":project,"snapshot_id":pin,"manifest_hash":pin},
        "layer_id":layer,"relative_path":path,"raw_sha256":evidence["identity"]["sha256"]});
    assert!(
        check_rows(&json!([row]), &[reference]).is_some(),
        "Invalid SDK source"
    );
    combined["source"] = row.clone();
    let options = [
        "--semantic-module",
        field(native, "module"),
        "--semantic-sha256",
        field(native, "sha256"),
        "--semantic-cache",
        field(native, "cache"),
        "--path",
        TARGET,
    ];
    let case = measurements::MODULE;
    for trial in 0..TRIALS {
        for kind in [trial % 2, 1 - trial % 2] {
            let commands: &[&str] = if kind == 0 {
                &["source-read", "semantic-query"]
            } else {
                &["module-source"]
            };
            let (mut time, mut peak, mut processes) = (0, 0, 0);
            for &command in commands {
                let mut args = vec![
                    python,
                    "-I",
                    "-B",
                    "-X",
                    "utf8",
                    "-m",
                    "rentgen_core",
                    command,
                    "--registry",
                    registry,
                    "--project",
                    project,
                    "--snapshot",
                    pin,
                ];
                if command == "source-read" {
                    args.extend(["--layer", layer, "--path", path, "--base64"]);
                } else {
                    args.extend(options);
                    if command == "semantic-query" {
                        args.extend(["--query", "identity"]);
                    }
                }
                let result = launcher("measure", &args);
                let actual = &result["payload"]["result"];
                assert!(
                    match command {
                        "source-read" => actual == &row,
                        "semantic-query" => &actual["semantic"] == evidence,
                        _ => actual[case] == combined,
                    },
                    "CLI and SDK differ for {command}"
                );
                if kind == 1 && trial == 0 {
                    count_session(launcher, &args, case, actual, counts);
                }
                let value = |key: &str| result[key].as_u64().filter(|&n| n > 0).unwrap();
                time += value("elapsed_us");
                peak = peak.max(value("peak_job_bytes"));
                processes += value("processes");
            }
            samples.push(
                json!({"case":case,"trial":trial,"path":(["before","after"][kind]),
                "elapsed_us":time,"peak_job_bytes":peak,"processes":processes}),
            );
        }
    }
}

fn metadata_equal(legacy: &Value, page: &Value, pin: &str, scan: usize) -> bool {
    let (Some(old), Some(new)) = (legacy["objects"].as_array(), page["rows"].as_array()) else {
        return false;
    };
    legacy["snapshot"]["snapshot_id"] == pin
        && page["snapshot"] == pin
        && page["profile"] == "metadata-descriptors-v1"
        && page["completeness"] == "supported_layer_inventory"
        && page["scanned"] == scan
        && page["reused"] == 5 - scan
        && page["total_matches"] == 2
        && legacy["total_matches"] == 2
        && old.len() == 2
        && new.len() == 2
        && old
            .iter()
            .zip(new)
            .zip(["base", "addon"])
            .all(|((left, right), layer)| {
                let source = &left["source_ref"];
                source["snapshot"] == legacy["snapshot"]
                    && source["relative_path"] == "Documents/Order.xml"
                    && source["layer_id"] == layer
                    && right["path"] == format!("{layer}/Documents/Order.xml")
                    && right["sha256"] == source["raw_sha256"]
                    && right["matched_field"]["name"] == "DueDate"
                    && [
                        "type",
                        "name",
                        "synonym",
                        "observed_uuid",
                        "uuid_status",
                        "matched_field",
                    ]
                    .iter()
                    .all(|k| left[*k] == right[*k])
            })
}

fn metadata_pairs(
    profile: &Value,
    pin: &str,
    work: &Path,
    samples: &mut Vec<Value>,
    counts: &mut Value,
    launcher: &impl Fn(&str, &[&str]) -> Value,
) {
    let native = &profile["semantic"];
    let (python, registry, project) = (
        field(profile, "python"),
        field(profile, "registry"),
        field(profile, "project_id"),
    );
    let term = "Срок поставки";
    let options = [
        "--semantic-module",
        field(native, "module"),
        "--semantic-sha256",
        field(native, "sha256"),
        "--semantic-cache",
    ];
    let counted = work.join("counted");
    let mut warm = Value::Null;
    for trial in 0..TRIALS {
        let dir = work.join(format!("metadata-{trial}"));
        fs::create_dir(&dir).unwrap();
        for (case, scan) in [(CASES[5], 5), (CASES[6], 0)] {
            let mut result = [Value::Null, Value::Null];
            for kind in [trial % 2, 1 - trial % 2] {
                let mut args = vec![
                    python,
                    "-I",
                    "-B",
                    "-X",
                    "utf8",
                    "-m",
                    "rentgen_core",
                    ["metadata-search", "semantic-query"][kind],
                    "--project",
                    project,
                    "--registry",
                    registry,
                    "--snapshot",
                    pin,
                    "--query",
                ];
                if kind == 0 {
                    args.push(term);
                } else {
                    args.extend(["metadata", "--name", term]);
                    args.extend(options);
                    args.push(dir.to_str().unwrap());
                }
                let mut m = launcher("measure", &args);
                eprintln!(
                    "Trial {trial}, {case}, path={kind}, processes={}",
                    m["processes"]
                );
                result[kind] = m["payload"]["result"].take();
                if kind == 1 && trial == 0 {
                    *args.last_mut().unwrap() = counted.to_str().unwrap();
                    count_session(launcher, &args, case, &result[kind], counts);
                }
                samples.push(json!({"case":case,"trial":trial,"path":(["before","after"][kind]),
                    "elapsed_us":m["elapsed_us"],"peak_job_bytes":m["peak_job_bytes"],"processes":m["processes"]}));
            }
            assert!(
                metadata_equal(&result[0], &result[1]["semantic"], pin, scan),
                "Metadata mismatch in {case}"
            );
            if scan == 0 {
                warm = result[1]["semantic"].take();
            }
        }
    }
    let mut sdk = vec![project, pin, term, "--registry", registry];
    sdk.extend(options);
    sdk.push(field(native, "cache"));
    assert!(
        launcher("metadata-sdk", &sdk) == warm,
        "SDK did not reuse the editor descriptor index"
    );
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
            && receipt["phases"]["first"]["descriptor_identity"] == true
            && receipt["phases"]["first"]["module_input_bound"] == true
            && receipt["phases"]["first"]["retained_inputs_checked"] == true
            && receipt["phases"]["restart"]["module_input_reopened"] == true
            && receipt["phases"]["restart"]["retained_inputs_reopened"] == true
            && receipt["phases"]["restart"]["descriptor_reopened"] == true
            && receipt["phases"]["restart"]["edt_identity"] == true
            && receipt["phases"]["restart"]["bsl_update_preview"] == true
            && receipt["phases"]["restart"]["bsl_update_conflict"] == true
            && receipt["phases"]["restart"]["bsl_update_resolution"] == true
            && receipt["phases"]["restart"]["git_verified"] == true
            && receipt["phases"]["restart"]["git_return_dirty"] == true
            && measurements::git_proof_valid(&receipt["phases"]["restart"]["git_proof"])
            && receipt["phases"]["restart"]["bsl_update_read_only"] == true
            && receipt["phases"]["restart"]["semantic_reopen"] == true
            && receipt["phases"]["restart"]["semantic_delta"] == true
            && receipt["phases"]["first"]["unlinked_opened"] == true
            && receipt["phases"]["restart"]["unlinked_reopened"] == true
            && receipt["phases"]["restart"]["unlinked_delta"] == true
            && receipt["phases"]["restart"]["source_batch_compare"] == true
            && receipt["phases"]["restart"]["metadata_index"] == true
            && receipt["phases"]["first"]["text_index"] == true
            && receipt["phases"]["restart"]["text_index"] == true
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
        let value = serde_json::from_slice::<Value>(&output.stdout).unwrap();
        if let Some(refused) = value.get("refused") {
            // Only the probe's reduced diagnostics may enter public logs.
            panic!(
                "Installed {action} refused={refused} line={} exit={} processes={}",
                value["line"], value["exit"], value["processes"]
            );
        }
        value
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
    let counted = work.join("counted");
    fs::create_dir(&counted).unwrap();
    let mut counts = json!({});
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
                eprintln!("Trial {trial}, {}, path={kind}", CASES[i]);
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
                eprintln!("Job processes={processes}");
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
                    *args.last_mut().unwrap() = counted.to_str().unwrap();
                    count_session(
                        &launcher,
                        &args,
                        CASES[i],
                        &measured["payload"]["result"],
                        &mut counts,
                    );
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
    let unlinked = launcher("unlinked-sdk", &sdk);
    let event = unlinked_proof(&unlinked, second, &hex(scope(registry, project)))
        .expect("Installed SDK did not preserve the unresolved form event");
    let mut cli = vec![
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
        second,
        "--query",
        "unlinked",
    ];
    cli.extend(options);
    cli.push(field(native, "cache"));
    assert!(
        launcher("measure", &cli)["payload"]["result"]["semantic"] == unlinked,
        "CLI and MCP disagree on the unresolved event or its hint"
    );
    let identity = launcher("identity-sdk", &sdk);
    let binding = &identity["identity"];
    assert!(
        identity["profile"] == "module-identity-v1"
            && identity["scope"] == hex(scope(registry, project))
            && identity["snapshot"] == second
            && identity["coverage"] == "partial"
            && identity["materialization_allowed"] == false
            && identity["identities"] == 4
            && identity["scanned"] == 2
            && identity["reused"] == 1
            && binding["project_id"] == project
            && binding["snapshot"] == second
            && binding["path"] == TARGET
            && binding["sha256"] == changed
            && binding["source_format"] == "designer_xml"
            && binding["object"]["path"] == "base/Documents/Order/Forms/Item.xml"
            && binding["object"]["uuid"] == "adc52bb8-354f-427a-9de7-0e6dc8114a01"
            && binding["owner"]["path"] == "base/Documents/Order.xml"
            && binding["owner"]["uuid"] == "6d493a08-e8f2-4c4b-a94b-0e5ef9e61331",
        "Installed SDK did not recheck both module descriptors"
    );
    let combined = launcher("module-sdk", &sdk);
    let upstream = replay_revision(&combined, None).expect("Invalid upstream module");
    let mut latest = replay_selection(&combined, None).unwrap();
    latest["head"] = pair["newer_head"].clone();
    module_pairs(
        &profile,
        &identity,
        combined,
        &mut samples,
        &mut counts,
        &launcher,
    );
    sdk[2] = "Probe";
    let hits = launcher("text-sdk", &sdk);
    let row = &hits["rows"][0];
    assert!(
        hits["profile"] == "module-literal-v1"
            && hits["query_sha256"] == hex(digest(b"Probe"))
            && hits["scope"] == hex(scope(registry, project))
            && hits["snapshot"] == second
            && hits["scanned"] == 0
            && hits["reused"] == 4
            && hits["total_matches"] == 1
            && hits["rows"].as_array().is_some_and(|r| r.len() == 1)
            && row["kind"] == "text"
            && row["path"] == TARGET
            && row["sha256"] == changed
            && row["line"] == 1
            && row["column"] == 11
            && row["length"] == 5,
        "Installed SDK did not reopen the verified literal occurrence"
    );
    source_pairs(&profile, &scenario, &mut samples, &mut counts, &launcher);
    metadata_pairs(
        &profile,
        second,
        &work,
        &mut samples,
        &mut counts,
        &launcher,
    );
    assert!(
        session_counts_valid(&counts),
        "Unexpected retained read counts"
    );
    let medians = medians(&samples).expect("Incomplete or regressed Windows Job pairs");
    // Reopen the old snapshot only after all cache-sensitive measurements.
    sdk[1] = first;
    sdk[2] = TARGET;
    let historical = launcher("module-sdk", &sdk);
    let checked = launcher("verified-sdk", &sdk);
    let manual = &pair["manual"];
    let saved = launcher(
        "measure",
        &[
            python,
            "-I",
            "-B",
            "-X",
            "utf8",
            "-m",
            "rentgen_core",
            "draft-get",
            "--registry",
            registry,
            "--project",
            project,
            "--draft-id",
            field(manual, "draft_id"),
            "--revision",
            "1",
        ],
    );
    let draft = &saved["payload"]["result"];
    assert!(
        historical["source"]["ref"] == scenario["ref"]
            && draft["receipt"] == *manual
            && manual["revision"] == 1,
        "Historical SDK page or draft-get receipt differs"
    );
    let base = replay_revision(&historical, None).expect("Invalid base module");
    let saved = replay_revision(&historical, Some((draft, field(&scenario, "edited"))))
        .expect("Invalid historical draft");
    let pins = |key: &str| json!({"base":base[key],"upstream":upstream[key],"draft":saved[key]});
    let inputs = pins("module_input_id");
    let build_inputs = pins("build_inputs_id");
    let selected =
        replay_selection(&historical, Some((draft, field(&scenario, "edited")))).unwrap();
    let verification = verified_inputs::replay(
        &checked,
        &selected,
        Some(field(&scenario, "edited").as_bytes()),
    )
    .expect("Installed SDK input verification differs from the saved draft");
    let debug = breakpoint_probe::replay(
        &checked,
        &selected,
        field(&scenario, "edited").as_bytes(),
        &verification,
    )
    .expect("Recorded debugger events disagree with the verified SDK draft");
    assert!(
        checked["scope"] == hex(scope(registry, project))
            && checked["source"] == historical["source"]
            && checked["scanned"] == 3
            && verification["build_inputs_id"] == build_inputs["draft"]
            && verification["module_input_id"] == inputs["draft"]
    );
    for phase in ["first", "restart"] {
        assert_eq!(
            receipt["phases"][phase]["verified_set_id"],
            verification["verification"]["source_set_id"]
        );
    }
    let comparison = rentgen_workbench_runtime::revision::compare_inputs(
        &serde_json::to_vec(&selected).unwrap(),
        &serde_json::to_vec(&latest).unwrap(),
    )
    .expect("The historical comparison could not be replayed");
    let editor_inputs = &receipt["phases"]["restart"]["retained_inputs"];
    assert!(
        ["base", "draft", "upstream"]
            .into_iter()
            .all(|key| editor_inputs[key] == build_inputs[key])
            && comparison["selected_inputs_id"] == build_inputs["draft"]
            && comparison["head_inputs_id"] == build_inputs["upstream"]
            && comparison["module_matches"] == false
            && comparison["inputs_match"] == false
            && comparison["descriptors_match"] == true
            && comparison["other_files_match"] == true
            && comparison["write_allowed"] == false
            && comparison["live_verified"] == false
    );
    let source_sets = json!({"base":base["source_set"],"upstream":upstream["source_set"]});
    for side in ["base", "upstream"] {
        assert!(
            source_sets[side]["files"] == 14
                && source_sets[side]["layers"] == 3
                && source_sets[side]["snapshot_input_id"] == inputs[side]
        );
    }
    assert!(
        measurements::module_inputs_valid(&inputs)
            && measurements::module_inputs_valid(&build_inputs)
            && base["source_set"] == saved["source_set"]
            && base["source_set"]["source_set_id"] == pair["first_set_id"]
            && build_inputs["base"] == pair["first_build_inputs_id"]
            && build_inputs["draft"] == pair["draft_build_inputs_id"]
            && inputs["upstream"] == identity["module_input_id"]
            && inputs["base"] == pair["first_input_id"]
            && inputs["draft"] == pair["draft_input_id"],
        "Installed SDK, historical CLI and editor bindings differ"
    );
    let git_proof = git_replay::verify(&profile, &scenario, &pair, &receipt, &launcher);
    let compile = compile_replay::verify(root, &profile, &scenario, &receipt, &launcher);
    println!("{medians}");
    let report = json!({"schema":3,"source_commit":commit,"baseline_commit":BASE,
        "git_proof":git_proof,"compile_inputs":compile,
        "baseline_exe_sha256":sha(Path::new(&old)),"semantic_module_sha256":hash,
        "wheel_sha256":receipt["artifact_bindings"]["wheel_sha256"],
        "scope":"installed Windows CPython, four modules and three forms, page of references, shared OS cache",
        "measurement":"process creation to drained Job, peak Windows Job committed bytes over full tree, alternating order",
        "two_sources":"base and extension, same relative path, identical bytes by SourceRef, sum time and max peak of sequential Jobs",
        "installed_mcp_batch_matched":true,"installed_mcp_text_matched":true,"installed_mcp_identity_matched":true,
        "installed_mcp_unlinked_matched":true,"unlinked_event":event,
        "installed_mcp_module_source_matched":true,"module_inputs":inputs,
        "build_inputs":build_inputs,"source_sets":source_sets,"input_comparison":comparison,
        "verified_draft":verification,"breakpoint_replay":debug,
        "module_source":"Same wheel, source-read plus identity vs module-source, sum time and max peak of sequential Jobs",
        "metadata":"Legacy metadata-search versus the persistent descriptor index, five descriptors across three layers",
        "session_counts":counts,"installed_mcp_metadata_matched":true,
        "identical_results_and_images":true,"installed_mcp_reopened_editor_index":true,
        "medians":medians,"samples":samples});
    let mut output = fs::File::create_new(root.join("evidence/semantic.json")).unwrap();
    output
        .write_all(&serde_json::to_vec_pretty(&report).unwrap())
        .unwrap();
}

#[test]
fn unlinked_proof_never_turns_a_comment_into_a_definition() {
    let row = json!({"kind":"handler","name":"Withdrawn","event_ordinal":2,"line":null,
        "path":"addon/Documents/Order/Forms/Item/Ext/Form.xml","owner":"addon/Documents/Order.xml",
        "module":"addon/Documents/Order/Forms/Item/Ext/Form/Module.bsl",
        "sha256":"dcbf8c2ca4ddeb773ccc4a2dcb5803018ada4d402b8b00d33e259f0a92573b57",
        "module_sha256":"7a2128df745eb87edc69b08b20999798fed7ae4ae082107a3eb63e63acbe7121",
        "form_line":2,"hint_line":5,"unresolved":"FORM_HANDLER_NOT_FOUND","evidence":"COMMENTED_DECLARATION"});
    let page = json!({"profile":"bsl-lexical-forms-v1","snapshot":"p","scope":"a",
        "rows":[row],"next_offset":null,"scanned":0,"reused":7,"counts":{"handlers":4,"linked":3}});
    let proof = unlinked_proof(&page, "p", "a").unwrap();
    assert_eq!(proof["hint_line"], 5);
    assert!(proof.get("path").is_none() && proof.get("name").is_none());
    assert!(unlinked_proof(&page, "p", "b").is_none());
    assert!(unlinked_proof(&page, "q", "a").is_none());
    for field in row.as_object().unwrap().keys() {
        let mut copy = page.clone();
        copy["rows"][0].as_object_mut().unwrap().remove(field);
        assert!(unlinked_proof(&copy, "p", "a").is_none(), "{field}");
    }
    let mut forged = page;
    forged["rows"][0]["line"] = json!(5);
    assert!(unlinked_proof(&forged, "p", "a").is_none());
}

#[test]
fn sdk_and_historical_draft_must_replay_the_exact_module() {
    let fixture: Value =
        serde_json::from_str(include_str!("../tests/fixtures/revision-bound-draft.json")).unwrap();
    let selected = &fixture["selection"];
    let reference = &selected["source_ref"];
    let id = &selected["snapshot_input_id"];
    let text = "\u{feff}Процедура Тест()\r\nКонецПроцедуры\r\n";
    let bytes = json!({"base64":STANDARD.encode(text),"size_bytes":text.len(),"raw_sha256":reference["raw_sha256"]});
    let mut page = json!({"source":{"ref":reference,"data":bytes["base64"],"encoding":"base64",
        "size_bytes":text.len(),"raw_sha256":bytes["raw_sha256"]},"identity":selected["identity"],"module_input_id":id});
    let mut receipt = selected["draft"].clone();
    receipt["source_ref"] = reference.clone();
    receipt["proposal_content_id"] = selected["proposal_content_id"].clone();
    let mut saved = json!({"receipt":receipt,"proposal":{"content_id":receipt["proposal_content_id"],
        "source_ref":reference,"replacement":bytes,"original":bytes}});
    assert_eq!(replay_input(&page, None).as_deref(), id.as_str());
    let exact = replay_input(&page, Some((&saved, text))).unwrap();
    let mut set = json!({"schema":1,"scope":"retained-sources-v1","layers":3,"files":14,
        "other_bytes":1024,"other_sha256":"b".repeat(64),"snapshot_input_id":id});
    set["source_set_id"] = json!(hex(digest(set.to_string().as_bytes())));
    page["source_set"] = set;
    let base = replay_revision(&page, None).unwrap();
    let updated = replay_revision(&page, Some((&saved, text))).unwrap();
    assert_eq!(base["source_set"], updated["source_set"]);
    assert_ne!(base["build_inputs_id"], updated["build_inputs_id"]);
    let exact_selection = replay_selection(&page, Some((&saved, text))).unwrap();
    let check =
        |page: &Value| verified_inputs::replay(page, &exact_selection, Some(text.as_bytes()));
    assert!(check(&page).is_none());
    let mut verified = page.clone();
    verified["profile"] = json!("module-identity-v1");
    verified["snapshot"] = selected["identity"]["snapshot"].clone();
    verified["coverage"] = json!("partial");
    verified["materialization_allowed"] = json!(false);
    verified["scanned"] = json!(3);
    verified["reused"] = json!(0);
    verified["verification"] = json!({"schema":1,"scope":"verified-retained-sources-v1",
        "files":14,"module_bytes":text.len(),"bytes":1024+text.len(),
        "source_set_id":verified["source_set"]["source_set_id"],"write_allowed":false,"live_verified":false});
    assert_eq!(
        check(&verified).unwrap()["build_inputs_id"],
        updated["build_inputs_id"]
    );
    let proof = check(&verified).unwrap();
    let replay =
        |text: &[u8], p: &Value| breakpoint_probe::replay(&verified, &exact_selection, text, p);
    let tested = replay(text.as_bytes(), &proof).unwrap();
    assert_eq!(tested["points"][0]["state"], "bound");
    assert_eq!(tested["changes"]["revision"], "revision_changed");
    assert_eq!(tested["delayed"]["state"], "stale");
    assert!(replay(b"different bytes", &proof).is_none());
    let mut swapped = proof;
    swapped["build_inputs_id"] = json!("e".repeat(64));
    assert!(replay(text.as_bytes(), &swapped).is_none());
    for pointer in [
        "/verification/bytes",
        "/source/data",
        "/identity/sha256",
        "/source_set/files",
        "/reused",
    ] {
        let mut bad = verified.clone();
        *bad.pointer_mut(pointer).unwrap() = json!(1);
        assert!(check(&bad).is_none(), "{pointer}");
    }
    let mut wrong = page.clone();
    wrong["source_set"]["files"] = json!(9);
    assert!(replay_revision(&wrong, None).is_none());
    assert_eq!(
        fixture["observations"]["artifact"]["module_input_id"],
        exact
    );
    assert!(replay_input(&page, Some((&saved, "other"))).is_none());
    saved["receipt"]["revision"] = json!(3);
    assert_ne!(replay_input(&page, Some((&saved, text))).unwrap(), exact);
    saved["proposal"]["content_id"] = json!("0".repeat(64));
    assert!(replay_input(&page, Some((&saved, text))).is_none());
    page["module_input_id"] = json!(exact);
    assert!(replay_input(&page, None).is_none());
}

#[test]
fn both_sources_must_match_their_order_and_actual_bytes() {
    let refs = [
        json!({"raw_sha256":hex(digest(b"x"))}),
        json!({"raw_sha256":hex(digest(b"y"))}),
    ];
    let mut page = json!([{"ref":refs[0],"encoding":"base64","size_bytes":1,"data":"eA==","raw_sha256":refs[0]["raw_sha256"]},
        {"ref":refs[1],"encoding":"base64","size_bytes":1,"data":"eQ==","raw_sha256":refs[1]["raw_sha256"]}]);
    assert_eq!(check_rows(&page, &refs), Some(2));
    assert_eq!(check_rows(&json!([page[0]]), &refs[..1]), Some(1));
    assert_eq!(check_rows(&json!([page[0]]), &refs[1..]), None);
    page.as_array_mut().unwrap().reverse();
    assert_eq!(check_rows(&page, &refs), None);
    page.as_array_mut().unwrap().reverse();
    page[1]["data"] = json!("eA==");
    assert_eq!(check_rows(&page, &refs), None);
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
}
