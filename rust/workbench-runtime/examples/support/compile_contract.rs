//! Known synthetic source and order shared by the installed reader and the bundle check.
//! These constants belong to a disposable project. No native runtime is involved.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const RUN: &str = "349c413b-16a9-4c66-b8e5-7c41b2602111";
pub const LEGACY: &str = "349c413b-16a9-4c66-b8e5-7c41b2602110";
pub const DRAFT: &str = "f8e8cb73-08e7-4b38-ab23-ae0aaefebf21";
pub const SAVE: &str = "da776ec1-0aed-47e2-8159-3d856358b921";
pub const TARGET: &str = "CommonModules/Probe/Ext/Module.bsl";
pub const ORIGINAL: &str = "Procedure Sample() Export\r\n    X = 1;\r\nEndProcedure\r\n";
pub const CANDIDATE: &str = "Procedure Sample() Export\r\n    X = 42;\r\nEndProcedure\r\n";
pub const EXECUTABLE: &[u8] = b"synthetic executable identity only";
pub const CONFIG: &str = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Configuration uuid="7e924aed-6a9a-4fe5-a304-00056b8bb940"><Properties><Name>Fixture</Name></Properties></Configuration></MetaDataObject>"#;
pub const XML: &str = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><CommonModule uuid="e907b315-5664-4ac4-b783-83cb92ddb542"><Properties><Name>Probe</Name></Properties></CommonModule></MetaDataObject>"#;

pub fn sequence(trial: usize) -> [&'static str; 3] {
    let mut operations = ["ordinary", "legacy", "bound"];
    operations.rotate_left((trial / 2) % 3);
    if trial % 2 == 1 {
        operations.reverse();
    }
    operations
}

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub fn inventory(module: &str) -> (String, usize) {
    let rows = [
        ("CommonModules/Probe.xml", XML),
        (TARGET, module),
        ("Configuration.xml", CONFIG),
    ]
    .map(|(path, data)| json!({"path":path,"size":data.len(),"sha256":hash(data.as_bytes())}));
    (
        hash(&serde_json::to_vec(&rows).unwrap()),
        CONFIG.len() + XML.len() + module.len(),
    )
}

/// Reconstruct both identities from the source fixture and selected project/snapshot.
pub fn identities(proof: &Value) -> (String, String) {
    let project = &proof["project_id"];
    let snapshot = &proof["snapshot_id"];
    let source = json!({"snapshot":{"project_id":project,"snapshot_id":snapshot,"manifest_hash":snapshot},
        "layer_id":"base","relative_path":TARGET,"raw_sha256":hash(ORIGINAL.as_bytes())});
    let proposal=hash(json!({"schema_version":1,"domain":"rentgen.source-proposal","source_ref":source,
        "policy":{"encoding":"utf-8","bom":false,"newline":"crlf","original_final_newline":true,"replacement_final_newline":true},
        "original":{"raw_sha256":source["raw_sha256"],"size_bytes":ORIGINAL.len()},
        "replacement":{"base64":STANDARD.encode(CANDIDATE),"size_bytes":CANDIDATE.len(),"raw_sha256":hash(CANDIDATE.as_bytes())}
    }).to_string().as_bytes());
    let key = json!({"schema":1,"kind":"rentgen.saved-compile-request","project_id":project,
        "run_id":RUN,"platform_executable_sha256":hash(EXECUTABLE),"draft_id":DRAFT,"revision":1,
        "operation_id":SAVE,"source_ref":source,"proposal_content_id":proposal});
    (proposal, hash(key.to_string().as_bytes()))
}

pub fn pair(legacy: &Value, proof: &Value) -> bool {
    let (proposal, ticket) = identities(proof);
    let (baseline, original) = inventory(ORIGINAL);
    let (candidate, changed) = inventory(CANDIDATE);
    if proof["draft_binding"] != "saved_operation"
        || proof["operation_id"] != SAVE
        || proof["run_id"] != RUN
        || proof["draft_id"] != DRAFT
        || proof["revision"] != 1
        || proof["candidate_sha256"] != hash(CANDIDATE.as_bytes())
        || proof["platform_executable_sha256"] != hash(EXECUTABLE)
        || proof["baseline_input_sha256"] != baseline
        || proof["baseline_bytes"] != original
        || proof["candidate_input_sha256"] != candidate
        || proof["candidate_bytes"] != changed
        || proof["proposal_content_id"] != proposal
        || proof["binding_id"] != ticket
        || proof["report_sha256"] == legacy["report_sha256"]
    {
        return false;
    }
    let mut expected = proof.clone();
    expected.as_object_mut().unwrap().remove("binding_id");
    expected["run_id"] = LEGACY.into();
    expected["draft_binding"] = "proposal_content_only".into();
    expected["report_sha256"] = legacy["report_sha256"].clone();
    *legacy == expected
}
