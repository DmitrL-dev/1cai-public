//! Offline benchmark. Only the generated inputs use synthetic source bindings.
//! The corpus pass checks lexical eligibility and in-memory edits without identities.
use rentgen_workbench_runtime::bsl_update::{preview, resolve};
#[cfg(not(target_arch = "wasm32"))]
use rentgen_workbench_runtime::bsl_update::{DeclarationSite, MemberComparison, MemberTransfer};
use serde_json::json;
use sha2::{Digest, Sha256};
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeMap;
use std::{env, fs, path::Path, time::Instant};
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

#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize)]
struct SiteCount {
    #[serde(flatten)]
    site: DeclarationSite,
    count: usize,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default, serde::Serialize)]
struct Coverage {
    modules: usize,
    outcomes: BTreeMap<&'static str, usize>,
    blocks: usize,
    multiple_bodies: usize,
    rejected_by_reason: BTreeMap<&'static str, BTreeMap<&'static str, usize>>,
    declaration_sites: BTreeMap<&'static str, Vec<SiteCount>>,
    #[serde(skip)]
    transfer: MemberTransfer,
}

#[cfg(not(target_arch = "wasm32"))]
impl Coverage {
    fn observe(&mut self, bytes: &[u8]) -> MemberComparison {
        let comparison = self.transfer.observe(bytes);
        self.modules += 1;
        let status = match comparison.strict {
            Ok(n) => {
                self.blocks += n;
                self.multiple_bodies += usize::from(n > 1);
                "layout_only"
            }
            Err((code, reason, site)) => {
                let reasons = self.rejected_by_reason.entry(code).or_default();
                *reasons.entry(reason).or_default() += 1;
                if let Some(site) = site {
                    let rows = self.declaration_sites.entry(reason).or_default();
                    match rows.binary_search_by_key(&site, |row| row.site) {
                        Ok(i) => rows[i].count += 1,
                        Err(i) => rows.insert(i, SiteCount { site, count: 1 }),
                    }
                }
                code
            }
        };
        *self.outcomes.entry(status).or_default() += 1;
        comparison
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default, serde::Serialize)]
struct MemberCandidate {
    modules: usize,
    blocks: usize,
    multiple_bodies: usize,
    outcomes: BTreeMap<&'static str, usize>,
    unchanged_boundaries: usize,
    skipped_modules: usize,
    skipped_members: usize,
    transitions: BTreeMap<&'static str, BTreeMap<&'static str, usize>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl MemberCandidate {
    fn observe(&mut self, comparison: MemberComparison) {
        self.modules += 1;
        self.skipped_members += comparison.skipped;
        self.skipped_modules += usize::from(comparison.skipped > 0);
        let (code, outcome) = match comparison.candidate {
            Ok(n) => {
                self.blocks += n;
                self.multiple_bodies += usize::from(n > 1);
                ("layout_only", "layout_only")
            }
            Err(error) => error,
        };
        *self.outcomes.entry(code).or_default() += 1;
        // Include the whole strict cohort, even when the first keyword
        // stayed ambiguous or a later check rejected the same module.
        match comparison.strict {
            Ok(_) => self.unchanged_boundaries += 1,
            Err((_, reason @ ("declaration_depth" | "declaration_nested"), _)) => {
                let row = self.transitions.entry(reason).or_default();
                *row.entry(outcome).or_default() += 1;
            }
            Err(_) => {}
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn corpus(dir: &Path) {
    let mut pending = vec![dir.to_owned()];
    let mut coverage = Coverage::default();
    let mut members = MemberCandidate::default();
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
            members.observe(coverage.observe(&fs::read(&path).unwrap()));
        }
    }
    let mut report = json!(coverage);
    report["member_candidate"] = json!(members);
    report["member_transfer"] = json!(coverage.transfer);
    println!("{report}");
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn corpus_reports_only_counts_and_fixed_labels() {
    use rentgen_workbench_runtime::bsl_update::MAX_SOURCE;

    let mut coverage = Coverage::default();
    coverage.observe(b"Procedure Secret()\nEndProcedure\nFunction Other()\nEndFunction");
    assert_eq!(json!(coverage)["rejected_by_reason"], json!({}));
    assert_eq!(json!(coverage)["declaration_sites"], json!({}));
    coverage.observe(b"// Private/Module.bsl");
    coverage.observe(b"");
    coverage.observe(b"Secret = 42;");
    coverage.observe(b"Procedure Hidden // Private/Path\n()\nEndProcedure");
    coverage.observe(b"Procedure Hidden() Export;\nEndProcedure");
    coverage.observe(b"Procedure OtherName() Export;\nEndProcedure");
    coverage.observe("Процедура Тест()\nПоле.Функция = 1; // Скрыто".as_bytes());
    coverage.observe(b"Outer(Private.Procedure());");
    coverage.observe(b"Secret\0");
    coverage.observe(&vec![0xff; MAX_SOURCE + 1]);
    assert_eq!(
        json!(coverage),
        json!({
            "modules":11, "blocks":2, "multiple_bodies":1,
            "outcomes":{"layout_only":1,"BSL_UPDATE_LAYOUT":8,"BSL_UPDATE_FORMAT":1,"BSL_UPDATE_LIMIT":1},
            "rejected_by_reason":{
                "BSL_UPDATE_LAYOUT":{"empty_or_comments":2,"no_bodies":1,
                    "declaration_comment":1,"declaration_semicolon":2,
                    "declaration_nested":1,"declaration_depth":1},
                "BSL_UPDATE_FORMAT":{"nul_or_bom":1},
                "BSL_UPDATE_LIMIT":{"source_bytes":1}
            },
            "declaration_sites":{
                "declaration_semicolon":[{"scope":"declaration","keyword":"procedure_en","dot":"none",
                    "shape":"export_semicolon","closing":"same_line","enclosing":"none","line":"code","count":2}],
                "declaration_nested":[{"scope":"body","keyword":"function_ru","dot":"identifier",
                    "shape":"before_equal","closing":"none","enclosing":"none","line":"comment","count":1}],
                "declaration_depth":[{"scope":"module","keyword":"procedure_en","dot":"identifier",
                    "shape":"call","closing":"same_line","enclosing":"paren","line":"code","count":1}]
            }
        })
    );
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn member_trial_counts_every_transition_without_names_or_text() {
    let mut strict = Coverage::default();
    let mut members = MemberCandidate::default();
    for input in [
        "Procedure Secret()\nEndProcedure",
        "Procedure A()\nX.Procedure = Y.Function;\nEndProcedure\nFunction B()\nEndFunction",
        "Procedure A()\nX.Function = \"Private/Path\";",
        "Procedure A()\nCall(X.Function());\nEndProcedure",
        "Procedure A()\nCall(X.Procedure);\nEndProcedure",
        "Procedure A();\nEndProcedure",
    ] {
        members.observe(strict.observe(input.as_bytes()));
    }
    assert_eq!(
        json!(members),
        json!({
            "modules":6,"blocks":4,"multiple_bodies":1,
            "outcomes":{"layout_only":3,"BSL_UPDATE_LAYOUT":3},
            "unchanged_boundaries":1,"skipped_modules":3,"skipped_members":4,
            "transitions":{
                "declaration_nested":{"layout_only":1,"body_end":1},
                "declaration_depth":{"layout_only":1,"declaration_depth":1}
            }
        })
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
        #[cfg(not(target_arch = "wasm32"))]
        "corpus" => corpus(dir),
        _ => panic!("unknown mode"),
    }
}
