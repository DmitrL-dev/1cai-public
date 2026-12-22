//! Offline benchmark. Only the generated inputs use synthetic source bindings.
//! The corpus pass measures lexical eligibility alone, without inventing identities.
use rentgen_workbench_runtime::bsl_update::{inspect_layout, preview, resolve};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, env, fs, path::Path, time::Instant};
#[path = "support/preview_module.rs"]
mod preview_module;
use preview_module::module;

fn sha(raw: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(raw.as_ref()))
}
fn fixture(dir: &Path, conflict: bool) {
    fs::create_dir(dir).unwrap();
    let mut sources = [
        module(false, false),
        module(true, false),
        module(false, true),
    ];
    if conflict {
        sources[2] = sources[2].replace("+ 17;", "+ 27003;");
    }
    let project = "d640f7c7-e3a9-4abf-8f69-e835b3ee1bfc";
    let path = "CommonModules/Склад/Ext/Module.bsl";
    let pin = |s: &str| json!({"project_id":project,"snapshot_id":s.repeat(64),"manifest_hash":s.repeat(64)});
    let source = |s: &str, v: &str| json!({"snapshot":pin(s),"layer_id":"base","relative_path":path,"raw_sha256":sha(v)});
    let binding = |s: &str, v: &str| {
        json!({"project_id":project,"snapshot":s.repeat(64),
        "path":format!("base/{path}"),"sha256":sha(v),"source_format":"designer_xml","encoding":"xml",
        "object":{"path":"base/CommonModules/Склад.xml","name":"Склад","kind":"CommonModule",
            "uuid":"1779fb0b-402b-4da9-ae35-b3d5c5d22fff","sha256":sha("synthetic")},"owner":null})
    };
    let header = json!({"base":binding("a",&sources[0]),"upstream":binding("b",&sources[2]),
        "source_ref":source("a",&sources[0]),"upstream_ref":source("b",&sources[2]),
        "head":{"project_id":project,"revision":2,"source_revision":1,"snapshot":pin("b")},
        "draft":{"draft_id":"73115a9a-95e4-4829-9589-fd7f0646571a","operation_id":"f55939c3-702c-4c7d-8d12-9239a7b84d3e",
            "revision":1,"sha256":sha(&sources[1])},
        "proposal_content_id":sha("fixture"),"sizes":sources.each_ref().map(String::len)});
    fs::write(dir.join("header.json"), header.to_string()).unwrap();
    if conflict {
        let result = preview(
            &serde_json::to_vec(&header).unwrap(),
            sources.concat().as_bytes(),
        )
        .unwrap();
        let parent = &result["plan"];
        assert_eq!(parent["conflicts"].as_array().unwrap().len(), 1);
        assert_eq!(parent["conflicts"][0]["name"], "Остаток17");
        assert!(result.get("candidate").is_none());
        let request = json!({"schema":1,"conflict_plan_id":parent["plan_id"],"choices":[{"index":0,"side":"current"}]});
        fs::write(dir.join("decisions.json"), request.to_string()).unwrap();
    }
    for (name, src) in ["base", "current", "upstream"].into_iter().zip(sources) {
        fs::write(dir.join(name), src).unwrap();
    }
    let expected = module(true, true);
    fs::write(dir.join("expected"), &expected).unwrap();
    println!(
        "{}",
        json!({"expected_sha256":sha(&expected),"bytes":expected.len(),"inputs":header["sizes"]})
    );
}

fn measure(dir: &Path, resolving: bool) {
    let header = fs::read(dir.join("header.json")).unwrap();
    let input = ["base", "current", "upstream"]
        .map(|f| fs::read(dir.join(f)).unwrap())
        .concat();
    let expected = fs::read_to_string(dir.join("expected")).unwrap();
    let decisions = resolving.then(|| fs::read(dir.join("decisions.json")).unwrap());
    let now = Instant::now();
    let result = match &decisions {
        Some(d) => resolve(&header, &input, d),
        None => preview(&header, &input),
    }
    .unwrap();
    let elapsed = now.elapsed().as_secs_f64() * 1000.;
    let plan = &result["plan"];
    if resolving {
        assert_eq!(plan["scope"], "bsl-body-resolution-v1");
        assert_eq!(plan["changes"][0]["conflict_index"], 0);
        assert_eq!(plan["write_allowed"], false);
    }
    assert_eq!(plan["blocks"], 1024);
    assert_eq!(plan["changes"][0]["name"], "Остаток17");
    assert_eq!(plan["changes"][1]["name"], "Остаток981");
    assert_eq!(plan["expected_diff"], json!({"current":[1],"upstream":[0]}));
    assert_eq!(result["candidate"], expected);
    assert_eq!(plan["candidate_sha256"], sha(&expected));
    println!(
        "{}",
        json!({"operation_ms":elapsed,"sha256":plan["candidate_sha256"],"plan_id":plan["plan_id"]})
    );
}

fn corpus(dir: &Path) {
    let mut pending = vec![dir.to_owned()];
    let mut counts = BTreeMap::new();
    let mut blocks = 0;
    let mut modules = 0;
    let mut multiple = 0;
    while let Some(path) = pending.pop() {
        assert!(path.symlink_metadata().unwrap().is_dir());
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            let path = entry.path();
            if kind.is_dir() {
                pending.push(path);
                continue;
            }
            assert!(kind.is_file());
            if !path.extension().is_some_and(|e| e == "bsl") {
                continue;
            }
            assert!(entry.metadata().unwrap().len() <= 16 * 1024 * 1024);
            modules += 1;
            let status = match inspect_layout(&fs::read(&path).unwrap()) {
                Ok(n) => {
                    blocks += n;
                    multiple += usize::from(n > 1);
                    "layout_only"
                }
                Err(e) => e,
            };
            *counts.entry(status).or_insert(0usize) += 1;
        }
    }
    println!(
        "{}",
        json!({"modules":modules,"outcomes":counts,"blocks":blocks,"multiple_bodies":multiple})
    );
}

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    assert_eq!(
        args.len(),
        2,
        "fixture|conflict-fixture|measure|resolve|corpus DIRECTORY"
    );
    let dir = Path::new(&args[1]);
    match args[0].to_str().unwrap() {
        "fixture" => fixture(dir, false),
        "conflict-fixture" => fixture(dir, true),
        "measure" => measure(dir, false),
        "resolve" => measure(dir, true),
        "corpus" => corpus(dir),
        _ => panic!("unknown mode"),
    }
}
