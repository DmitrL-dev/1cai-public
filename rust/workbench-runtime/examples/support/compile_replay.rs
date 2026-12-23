//! A separate, disposable Designer source project. Only registry, capture,
//! draft and read commands are issued. The comparison records below are
//! synthetic; there is deliberately no compiler executable or infobase.
use super::{digest, field, fs, hex, json, sha, Path, Value, TRIALS};

#[path = "compile_contract.rs"]
mod contract;
use contract::{CANDIDATE, CONFIG, DRAFT, EXECUTABLE, LEGACY, ORIGINAL, RUN, SAVE, TARGET, XML};

fn write(file: &Path, bytes: &[u8]) {
    use std::io::Write;
    fs::File::create_new(file)
        .unwrap()
        .write_all(bytes)
        .unwrap();
}

fn tree(root: &Path, module: &str) -> String {
    fs::create_dir(root).unwrap();
    fs::create_dir_all(root.join("CommonModules/Probe/Ext")).unwrap();
    let rows = [
        ("CommonModules/Probe.xml", XML),
        (TARGET, module),
        ("Configuration.xml", CONFIG),
    ]
    .map(|(path, data)| {
        write(&root.join(path), data.as_bytes());
        json!({"path":path,"size":data.len(),"sha256":hex(digest(data.as_bytes()))})
    });
    hex(digest(&serde_json::to_vec(&rows).unwrap()))
}

fn synthetic_run(root: &Path, saved: &Value, executable: &str, id: &str) -> Value {
    let run = root.join("state/platform-checks").join(id);
    fs::create_dir_all(run.parent().unwrap()).unwrap();
    fs::create_dir(&run).unwrap();
    let mut subject = json!({"source_ref":saved["source_ref"],"proposal_content_id":saved["proposal_content_id"],
        "platform_executable_sha256":executable,"platform_executable":root.join("absent/1cv8.exe"),
        "profile":"native-compile-v1"});
    if id == RUN {
        subject = rentgen_workbench_runtime::revision::compile::bind_launch(
            field(saved, "project_id"),
            field(&saved["source_ref"]["snapshot"], "snapshot_id"),
            id,
            (DRAFT, 1, SAVE),
            saved.to_string().as_bytes(),
            subject.to_string().as_bytes(),
        )
        .unwrap();
    } else {
        assert_eq!(id, LEGACY);
    }
    let request = json!({"schema":1,"project_id":saved["project_id"],"run_id":id,"input":subject,
        "requested_by":saved["actor"],"created_at":"2026-12-01T00:00:00+00:00",
        "execution_policy":"native-resources-v1","admission":{
            "policy":"native-admission-v1","retention":"retain_all_no_eviction","retained_run_limit":256,
            "reserve_bytes":8589934592_u64,"disk_limits":{"run_bytes":8589934592_u64,"project_bytes":34359738368_u64,
            "free_bytes":4294967296_u64,"entries":200000}}});
    write(&run.join("request.json"), request.to_string().as_bytes());
    let mut report = json!({"schema":1,"run_id":id,"source_ref":saved["source_ref"],
        "proposal_content_id":saved["proposal_content_id"],"candidate_sha256":hex(digest(CANDIDATE.as_bytes())),
        "platform_executable_sha256":executable,"evidence":"local_unattested","runtime_dependencies":"not_fully_pinned",
        "tests":{"status":"not_run"},"apply":{"status":"unavailable"}});
    let steps = [
        "create",
        "baseline-load",
        "baseline-dump",
        "baseline-check",
        "candidate-load",
        "candidate-dump",
        "candidate-check",
    ]
    .map(|name| {
        let mut step = json!({"name":name,"exit_code":if name=="candidate-check" {101}else{0},
                "elapsed_ms":0,"log":"synthetic record"});
        for key in ["log", "stdout", "stderr"] {
            let data = if key == "log" { "synthetic record" } else { "" };
            write(&run.join(format!("{name}.{key}")), data.as_bytes());
            step[format!("{key}_sha256")] = hex(digest(data.as_bytes())).into();
        }
        step
    });
    report["analysis"] = json!({"contexts":["-Server","-ExternalConnection","-ThinClient","-ThickClientManagedApplication"],
        "steps":steps});
    for (phase, module, status) in [
        ("baseline", ORIGINAL, "passed"),
        ("candidate", CANDIDATE, "diagnostics_present"),
    ] {
        report[format!("{phase}_input_sha256")] = tree(&run.join(phase), module).into();
        let file = run.join(format!("{phase}-roundtrip")).join(TARGET);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let native = format!("\u{feff}{}", module.replace("\r\n", "\n"));
        write(&file, native.as_bytes());
        report["analysis"][phase] = json!({"status":status,"native_module_sha256":hex(digest(native.as_bytes())),
            "module_text_verified":true});
    }
    if id == RUN {
        report["saved_draft"] = subject["saved_draft"].clone();
    }
    report["report_sha256"] = hex(digest(report.to_string().as_bytes())).into();
    write(&run.join("report.json"), report.to_string().as_bytes());
    report
}

pub fn verify(
    root: &Path,
    profile: &Value,
    scenario: &Value,
    receipt: &Value,
    launcher: &impl Fn(&str, &[&str]) -> Value,
) -> Value {
    let scanner = field(scenario, "scanner");
    let pin = &profile["semantic"];
    assert!(receipt["artifact_bindings"]["scanner_sha256"] == sha(Path::new(scanner)));
    let folder = root.join("compile-inputs");
    fs::create_dir(&folder).unwrap();
    let source = folder.join("source");
    let expected = tree(&source, ORIGINAL);
    let registry = folder.join("registry.sqlite3");
    let call = |name: &str, project: Option<&str>, extra: &[&str]| {
        assert!(matches!(
            name,
            "registry-init"
                | "project-register"
                | "capture"
                | "project-head"
                | "proposal-create"
                | "draft-save"
                | "proposal-platform-result"
        ));
        let mut args = vec![
            field(profile, "python"),
            "-I",
            "-B",
            "-X",
            "utf8",
            "-m",
            "rentgen_core",
            name,
            "--registry",
            registry.to_str().unwrap(),
        ];
        if let Some(id) = project {
            args.extend(["--project", id]);
        }
        args.extend_from_slice(extra);
        let mut sample = launcher("measure", &args);
        let result = sample["payload"]["result"].take();
        assert!(result.is_object());
        (result, sample)
    };
    call("registry-init", None, &[]);
    let registration = call(
        "project-register",
        None,
        &[
            "--source-root",
            source.to_str().unwrap(),
            "--state-root",
            folder.join("state").to_str().unwrap(),
            "--name",
            "Compile input fixture",
            "--source-format",
            "designer_xml",
        ],
    )
    .0;
    let project = field(&registration, "project_id");
    let cli = |name: &str, args: &[&str]| call(name, Some(project), args);
    cli("capture", &["--scanner", scanner]);
    let head = cli("project-head", &[]).0;
    let snap = field(&head["snapshot"], "snapshot_id");
    let reference = json!({"snapshot":head["snapshot"],"layer_id":"base","relative_path":TARGET,
        "raw_sha256":hex(digest(ORIGINAL.as_bytes()))});
    let (r, p, b) = (
        folder.join("ref.json"),
        folder.join("proposal.json"),
        folder.join("new.bsl"),
    );
    write(&r, reference.to_string().as_bytes());
    write(&b, CANDIDATE.as_bytes());
    let doc = cli(
        "proposal-create",
        &[
            "--snapshot",
            snap,
            "--source-ref-json",
            r.to_str().unwrap(),
            "--replacement-file",
            b.to_str().unwrap(),
        ],
    )
    .0;
    write(&p, doc["proposal"].to_string().as_bytes());
    let saved = cli(
        "draft-save",
        &[
            "--snapshot",
            snap,
            "--draft-id",
            DRAFT,
            "--expected-revision",
            "0",
            "--operation-id",
            SAVE,
            "--proposal-json",
            p.to_str().unwrap(),
            "--title",
            "Compile inputs",
        ],
    )
    .0;
    assert!(saved["source_ref"] == reference && saved["operation_id"] == SAVE);
    assert_eq!(pin["compile_save"], true);
    let exe = hex(digest(EXECUTABLE));
    let report = synthetic_run(&folder, &saved, &exe, RUN);
    let prior = synthetic_run(&folder, &saved, &exe, LEGACY);
    assert_eq!(report["baseline_input_sha256"], expected);
    let mut samples = Vec::new();
    let mut pinned = None;
    let mut legacy = None;
    for trial in 0..TRIALS {
        for path in contract::sequence(trial) {
            let (id, expected, slot) = if path == "legacy" {
                (LEGACY, &prior, &mut legacy)
            } else {
                (RUN, &report, &mut pinned)
            };
            let mut args = vec!["--operation-id", id];
            if path != "ordinary" {
                args.extend([
                    "--verify-draft-id",
                    DRAFT,
                    "--revision",
                    "1",
                    "--platform-sha256",
                    &exe,
                    "--semantic-module",
                    field(pin, "module"),
                    "--semantic-sha256",
                    field(pin, "sha256"),
                ]);
                if path == "bound" {
                    args.extend(["--save-operation-id", SAVE]);
                }
            }
            let (reply, timing) = cli("proposal-platform-result", &args);
            if path != "ordinary" {
                let proof = &reply["compile_inputs"];
                assert!(
                    proof["scope"] == "retained-compile-inputs-v1"
                        && proof["run_id"] == id
                        && proof["draft_id"] == DRAFT
                        && proof["operation_id"] == SAVE
                        && proof["revision"] == 1
                        && proof["project_id"] == project
                        && proof["snapshot_id"] == snap
                        && proof["files"] == 3
                        && proof["status"] == "diagnostics"
                        && proof["baseline"] == "passed"
                        && proof["candidate"] == "diagnostics_present"
                        && proof["build"] == "unobserved"
                        && proof["database"] == "unobserved"
                        && proof["live_verified"] == false
                        && proof["write_allowed"] == false
                );
                for name in [
                    "baseline_input_sha256",
                    "candidate_input_sha256",
                    "report_sha256",
                    "candidate_sha256",
                    "proposal_content_id",
                    "platform_executable_sha256",
                ] {
                    assert_eq!(expected[name], proof[name]);
                }
                assert!(slot.get_or_insert_with(|| proof.clone()) == proof);
            } else {
                assert!(reply["status"] == "completed" && reply["report"] == report);
            }
            assert!(
                timing["elapsed_us"].as_u64().unwrap() > 0
                    && timing["peak_job_bytes"].as_u64().unwrap() > 0
            );
            samples.push(
                json!({"trial":trial, "path":path, "elapsed_us":timing["elapsed_us"],
                "peak_job_bytes":timing["peak_job_bytes"]}),
            );
        }
    }
    assert!(
        !folder.join("absent").exists()
            && [LEGACY, RUN].iter().all(|id| !folder
                .join("state/platform-checks")
                .join(id)
                .join("infobase")
                .exists())
    );
    assert_eq!(sha(&source.join(TARGET)), hex(digest(ORIGINAL.as_bytes())));
    let (old, proof) = (legacy.unwrap(), pinned.unwrap());
    assert!(contract::pair(&old, &proof));
    json!({"scope":"installed-reader-synthetic-compile-v2","native_executed":false,"proof":proof,"legacy":old,
        "samples":samples})
}

#[test]
fn synthetic_input_trees_match_the_rust_reader_before_running_the_windows_job() {
    use super::{corpus::Corpus, read};
    use base64::{engine::general_purpose::STANDARD, Engine};
    use rentgen_workbench_runtime::revision::compile::Check;
    use std::{env, path::PathBuf};
    struct Owned(PathBuf);
    impl Drop for Owned {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let path = env::temp_dir().join(format!("rentgen-compile-fixture-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let tmp = Owned(path);
    let source = tmp.0.join("source");
    fs::create_dir(&source).unwrap();
    let first = tree(&source.join("base"), ORIGINAL);
    let project = "11111111-1111-4111-8111-111111111111";
    let snapshot = "2".repeat(64);
    let executable = hex(digest(EXECUTABLE));
    let original = hex(digest(ORIGINAL.as_bytes()));
    let reference = json!({"snapshot":{"project_id":project,"snapshot_id":snapshot,"manifest_hash":snapshot},
        "layer_id":"base","relative_path":TARGET,"raw_sha256":original});
    let mut proposal = json!({"schema_version":1,"domain":"rentgen.source-proposal","source_ref":reference,
        "policy":{"encoding":"utf-8","bom":false,"newline":"crlf","original_final_newline":true,"replacement_final_newline":true},
        "original":{"raw_sha256":original,"size_bytes":ORIGINAL.len()},
        "replacement":{"base64":STANDARD.encode(CANDIDATE),"size_bytes":CANDIDATE.len(),
            "raw_sha256":hex(digest(CANDIDATE.as_bytes()))}});
    proposal["content_id"] = hex(digest(proposal.to_string().as_bytes())).into();
    let saved = json!({"project_id":project,"source_ref":reference,"draft_id":DRAFT,"revision":1,
        "operation_id":SAVE,"action":"draft.saved","status":"active","outcome":"committed",
        "actor":{"id":"test","authority":"local_os"},"proposal_content_id":proposal["content_id"]});
    let report = synthetic_run(&tmp.0, &saved, &executable, RUN);
    let run = tmp.0.join("state/platform-checks").join(RUN);
    assert_eq!(report, read(&run.join("report.json")));
    assert_eq!(report["baseline_input_sha256"], first);
    let record = json!({"status":"completed","run_id":RUN,"request":read(&run.join("request.json")),"report":report});
    let mut data = Corpus {
        root: source.clone(),
        entries: Vec::new(),
    };
    data.walk(&source, true);
    let check = Check {
        project,
        snapshot: &snapshot,
        draft: DRAFT,
        revision: 1,
        run: RUN,
        executable_sha256: &executable,
        layers: &[("base".into(), "base".into(), "designer_xml".into())],
    };
    let proof = check
        .verify_save(
            &mut data,
            saved.to_string().as_bytes(),
            proposal.to_string().as_bytes(),
            record.to_string().as_bytes(),
            Some(SAVE),
            |before, after| {
                for (dir, rows) in [("baseline", before), ("candidate", after)] {
                    let entries: Vec<Value> = serde_json::from_slice(rows).unwrap();
                    assert_eq!(entries.len(), 3);
                    for entry in entries {
                        let file = run.join(dir).join(field(&entry, "path"));
                        assert_eq!(sha(&file), entry["sha256"]);
                        assert_eq!(fs::metadata(&file).unwrap().len(), entry["size"]);
                    }
                }
                Ok("diagnostics".into())
            },
        )
        .unwrap();
    assert_eq!(proof["report_sha256"], report["report_sha256"]);
    let prior = synthetic_run(&tmp.0, &saved, &executable, LEGACY);
    let earlier = tmp.0.join("state/platform-checks").join(LEGACY);
    let old = json!({"status":"completed","run_id":LEGACY,"request":read(&earlier.join("request.json")),"report":prior});
    let original = Check {
        run: LEGACY,
        ..check
    }
    .verify(
        &mut data,
        saved.to_string().as_bytes(),
        proposal.to_string().as_bytes(),
        old.to_string().as_bytes(),
        |_, _| Ok("diagnostics".into()),
    )
    .unwrap();
    assert!(contract::pair(&original, &proof));
    let mut substituted = proof.clone();
    substituted["binding_id"] = "0".repeat(64).into();
    assert!(!contract::pair(&original, &substituted));
    assert_eq!(proof["status"], "diagnostics");
    assert_eq!(
        proof["baseline_bytes"],
        CONFIG.len() + XML.len() + ORIGINAL.len()
    );
    assert_eq!(
        proof["candidate_bytes"],
        CONFIG.len() + XML.len() + CANDIDATE.len()
    );
    assert!(!tmp.0.join("absent").exists() && !run.join("infobase").exists());
}
