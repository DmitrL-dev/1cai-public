//! Replay the complete sequence of retained reads used by previewBslUpdate.
//! Only the private, generated two-snapshot fixture is accepted.
use super::{
    digest, fs, hex, json, measure, scope, summarize, Engine, Path, Value, STANDARD, TRIALS,
};

fn input_id(header: &Value, key: &str, is_draft: bool) -> Value {
    let reference = if key == "base" {
        "source_ref"
    } else {
        "upstream_ref"
    };
    let mut selection = json!({"source_ref":header[reference],"identity":header[key]});
    if is_draft {
        selection["draft"] = header["draft"].clone();
        selection["proposal_content_id"] = header["proposal_content_id"].clone();
    }
    let report =
        rentgen_workbench_runtime::revision::compare(&serde_json::to_vec(&selection).unwrap(), b"")
            .unwrap();
    assert_eq!(report["module_input_id"].as_str().unwrap().len(), 64);
    report["module_input_id"].clone()
}

pub(super) fn run(
    args: Vec<String>,
    previous: Option<(String, String, String)>,
    scanner: Option<String>,
    bindings: bool,
    git: Option<[String; 2]>,
) {
    let [python, launcher, library, hash, root]: [String; 5] = args.try_into().unwrap();
    let installed = scanner.is_some();
    assert!(Path::new(&python).is_absolute());
    assert!(if installed {
        cfg!(target_os = "linux") && launcher == "installed" && previous.is_none()
    } else {
        cfg!(target_os = "macos") && Path::new(&launcher).is_absolute()
    });
    assert_eq!(hex(digest(&fs::read(&library).unwrap())), hash);
    let (prior, old_library, old_hash) =
        previous.unwrap_or_else(|| (launcher.clone(), library.clone(), hash.clone()));
    let root = Path::new(&root);
    assert!(root.is_absolute());
    let folder = root.join("preview");
    let registry = root.join("registry.sqlite3");
    let registry = registry.to_str().unwrap();
    let header: Value =
        serde_json::from_slice(&fs::read(folder.join("header.json")).unwrap()).unwrap();
    let project = header["base"]["project_id"].as_str().unwrap();
    let inputs = json!({"base":input_id(&header,"base",false),"upstream":input_id(&header,"upstream",false),
        "draft":input_id(&header,"base",true)});
    assert!(
        inputs["base"] != inputs["upstream"]
            && inputs["draft"] != inputs["base"]
            && inputs["draft"] != inputs["upstream"]
    );
    let profile = root.join("profile/identity.json");
    let mut common = vec!["--registry", registry, "--project", project];
    if installed {
        common.extend(["--identity-profile", profile.to_str().unwrap()]);
    }
    let draft = &header["draft"];
    let revision = draft["revision"].as_u64().unwrap().to_string();
    let expected = ["base", "current", "upstream"].map(|p| fs::read(folder.join(p)).unwrap());
    let expected_scope = hex(scope(registry, project));
    assert_ne!(header["base"]["snapshot"], header["upstream"]["snapshot"]);
    let mut samples = Vec::with_capacity(TRIALS * 2);
    let paths = ["before", "after"];
    let caches = paths.map(|name| {
        let path = root.join(format!("private-{name}"));
        let mut builder = fs::DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&path).unwrap();
        path
    });
    for trial in 0..TRIALS {
        for kind in [trial % 2, 1 - trial % 2] {
            let (entry, lib, sha) = if kind == 0 {
                (&prior, &old_library, &old_hash)
            } else {
                (&launcher, &library, &hash)
            };
            let mut elapsed = 0;
            let mut rss = 0;
            let mut calls = 0;
            let mut invoke = |name: &str, args: &[&str]| {
                let (us, peak, result) = measure(&python, entry, name, &common, args);
                elapsed += us;
                rss = rss.max(peak);
                calls += 1;
                result
            };
            let head = invoke("project-head", &[]);
            assert!(head == header["head"]);
            for (name, reference, file) in
                [("base", "source_ref", 0), ("upstream", "upstream_ref", 2)]
            {
                let binding = &header[name];
                let pin = binding["snapshot"].as_str().unwrap();
                let full_path = binding["path"].as_str().unwrap();
                let (layer, path) = full_path.split_once('/').unwrap();
                let mut query = vec![
                    "--snapshot",
                    pin,
                    "--path",
                    full_path,
                    "--semantic-module",
                    lib,
                    "--semantic-sha256",
                    sha,
                    "--semantic-cache",
                    caches[kind].to_str().unwrap(),
                ];
                let (row, page) = if kind == 0 && !bindings {
                    let source = invoke(
                        "source-read",
                        &[
                            "--snapshot",
                            pin,
                            "--layer",
                            layer,
                            "--path",
                            path,
                            "--base64",
                        ],
                    );
                    query.extend(["--query", "identity"]);
                    (source, invoke("semantic-query", &query)["semantic"].take())
                } else {
                    let mut page = invoke("module-source", &query)["module_source"].take();
                    (page["source"].take(), page)
                };
                assert!(
                    page["scope"] == expected_scope
                        && page["snapshot"] == pin
                        && page["identity"] == *binding
                        && page["coverage"] == "partial"
                        && page["materialization_allowed"] == false
                );
                if installed || kind == 1 || page.get("module_input_id").is_some() {
                    assert_eq!(page["module_input_id"], inputs[name]);
                }
                let raw = STANDARD.decode(row["data"].as_str().unwrap()).unwrap();
                assert!(
                    raw == expected[file]
                        && row["ref"] == header[reference]
                        && row["raw_sha256"] == hex(digest(&raw))
                        && row["encoding"] == "base64"
                        && row["size_bytes"] == raw.len()
                );
            }
            let saved = invoke(
                "draft-get",
                &[
                    "--draft-id",
                    draft["draft_id"].as_str().unwrap(),
                    "--revision",
                    &revision,
                ],
            );
            let receipt = &saved["receipt"];
            let replacement = &saved["proposal"]["replacement"];
            let raw = STANDARD
                .decode(replacement["base64"].as_str().unwrap())
                .unwrap();
            assert!(
                receipt["draft_id"] == draft["draft_id"]
                    && receipt["revision"] == draft["revision"]
                    && receipt["operation_id"] == draft["operation_id"]
                    && receipt["source_ref"] == header["source_ref"]
                    && receipt["proposal_content_id"] == header["proposal_content_id"]
                    && raw == expected[1]
                    && replacement["raw_sha256"] == draft["sha256"]
                    && draft["sha256"] == hex(digest(&raw))
            );
            assert!(invoke("project-head", &[]) == head);
            assert_eq!(calls, if bindings { 5 } else { [7, 5][kind] });
            samples.push(
                json!({"trial":trial,"path":paths[kind],"elapsed_us":elapsed,
                "peak_rss_bytes":rss,"processes":calls}),
            );
        }
    }
    let medians = summarize(&samples, &paths);
    let verified = rentgen_workbench_runtime::bsl_update::preview(
        &serde_json::to_vec(&header).unwrap(),
        &expected.concat(),
    )
    .unwrap();
    let plan = &verified["plan"];
    assert!(
        verified["candidate"] == super::preview_module::module(true, true)
            && verified["module_inputs"] == inputs
            && plan["blocks"] == 1024
            && plan["expected_diff"] == json!({"current":[1],"upstream":[0]})
            && plan["write_allowed"] == false
    );
    let mut report = json!({"schema":1,"installed":installed,"sizes":expected.map(|v|v.len()),
        "scanner_sha256":scanner,"base":header["base"]["snapshot"],"upstream":header["upstream"]["snapshot"],
        "plan_id":plan["plan_id"],"candidate_sha256":plan["candidate_sha256"],"module_inputs":inputs,
        "same_commands":bindings,
        "prior_module_sha256":old_hash,"module_sha256":hash,"identical_inputs":true,
        "samples":samples,"medians":medians,
        "method":"alternating order, fresh CLI, sum wall times including /usr/bin/time, max process RSS across sequential calls"});
    if let Some(pins) = git {
        assert!(installed && prior == "installed" && launcher == "installed");
        report["access"] = super::access::verify(
            &python,
            root,
            &header,
            &inputs["base"],
            &caches[1],
            &library,
            &hash,
        );
        report["git"] = super::git::verify(root, &header, plan, pins, |cmd, args| {
            let mut params = args.to_vec();
            if cmd == "snapshot-git-base" {
                params.extend([
                    "--semantic-module",
                    library.as_str(),
                    "--semantic-sha256",
                    hash.as_str(),
                ]);
            }
            measure(&python, &launcher, cmd, &common, &params)
        });
    }
    println!("{report}");
}
