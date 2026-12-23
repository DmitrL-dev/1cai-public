//! Recheck the retained source bindings in installed development receipts.
use super::measurements::{module_inputs_valid, TRIALS};
use rentgen_workbench_runtime::revision::SourceSet;
use serde_json::{json, Value};
#[path = "compile_contract.rs"]
mod contract;

fn sha(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}

pub(super) fn read_only(value: &Value, scope: &str) -> bool {
    value["schema"] == 1
        && value["scope"] == scope
        && value["live_verified"] == false
        && value["write_allowed"] == false
}

fn compile(sample: &Value) -> bool {
    let proof = &sample["proof"];
    if sample["scope"] != "installed-reader-synthetic-compile-v2"
        || sample["native_executed"] != false
        || !read_only(proof, "retained-compile-inputs-v1")
        || !sha(&sample["legacy"]["report_sha256"])
        || !contract::pair(&sample["legacy"], proof)
        || proof["build"] != "unobserved"
        || proof["database"] != "unobserved"
        || proof["files"] != 3
        || proof["baseline"] != "passed"
        || proof["candidate"] != "diagnostics_present"
        || proof["status"] != "diagnostics"
        || proof["evidence"] != "local_unattested"
        || proof["tests"] != "not_run"
        || proof["runtime_dependencies"] != "not_fully_pinned"
        || proof["baseline_input_sha256"] == proof["candidate_input_sha256"]
        || ![
            "snapshot_id",
            "proposal_content_id",
            "candidate_sha256",
            "platform_executable_sha256",
            "report_sha256",
            "baseline_input_sha256",
            "candidate_input_sha256",
            "build_inputs_id",
            "source_set_id",
            "module_input_id",
        ]
        .iter()
        .all(|key| sha(&proof[key]))
    {
        return false;
    }
    sample["samples"].as_array().is_some_and(|rows| {
        rows.len() == 3 * TRIALS
            && rows.iter().enumerate().all(|(i, row)| {
                row["trial"] == i / 3
                    && row["path"] == contract::sequence(i / 3)[i % 3]
                    && ["elapsed_us", "peak_job_bytes"]
                        .iter()
                        .all(|key| row[key].as_u64().is_some_and(|v| v > 0))
            })
    })
}

pub fn retained(phases: &Value, bench: &Value) -> bool {
    let base = &bench["source_sets"]["base"];
    compile(&bench["compile_inputs"])
        && phases["first"]["retained_inputs_checked"] == true
        && phases["restart"]["retained_inputs_reopened"] == true
        && ["first", "restart"]
            .iter()
            .all(|phase| phases[phase]["verified_set_id"] == base["source_set_id"])
        && ["base", "draft", "upstream"]
            .iter()
            .all(|side| phases["restart"]["retained_inputs"][side] == bench["build_inputs"][side])
        && bindings(bench, &bench["verified_draft"], 3, 14)
}

// Independent of the producer. Require the full set of expected outcomes,
// including the reported shift to the next line and a stale late reply.
pub(super) fn breakpoint_record(saved: &Value) -> Value {
    json!({"schema":1,"scope":"retained-draft-synthetic-breakpoints-v1",
        "native_executed":false,"live_verified":false,"write_allowed":false,
        "build_inputs_id":saved["build_inputs_id"],"module_input_id":saved["module_input_id"],
        "saved_sha256":saved["saved_sha256"],
        "points":[
            {"request":1,"requested":{"line":1,"column":1},"state":"bound","resolved":{"line":2,"column":1}},
            {"request":2,"requested":{"line":1,"column":11},"state":"rejected","reason":"no_executable_code"},
            {"request":3,"requested":{"line":2,"column":1},"state":"pending"}
        ],
        "changes":{"session_id":"session_changed","connection_id":"connection_changed",
            "process_instance_id":"process_changed","revision":"revision_changed"},
        "delayed":{"request":1,"requested":{"line":1,"column":1},"state":"stale","reason":"execution_changed"}
    })
}

pub(super) fn bindings(bench: &Value, saved: &Value, layers: u64, files: u64) -> bool {
    let (sets, modules, inputs) = (
        &bench["source_sets"],
        &bench["module_inputs"],
        &bench["build_inputs"],
    );
    let (base, head) = (&sets["base"], &sets["upstream"]);
    let latest = &bench["input_comparison"];
    let proof = &saved["verification"];
    if !module_inputs_valid(inputs)
        || !module_inputs_valid(modules)
        || base["other_sha256"] != head["other_sha256"]
        || base["other_bytes"] != head["other_bytes"]
        || base["source_set_id"] == head["source_set_id"]
    {
        return false;
    }
    for side in ["base", "draft", "upstream"] {
        let pin = if side == "draft" { "base" } else { side };
        let Ok(set) = serde_json::from_value::<SourceSet>(sets[pin].clone()) else {
            return false;
        };
        let recomputed = set.checked_build_id(
            modules[pin].as_str().unwrap(),
            modules[side].as_str().unwrap(),
        );
        if sets[pin]["layers"] != layers
            || sets[pin]["files"] != files
            || recomputed.as_deref() != inputs[side].as_str()
        {
            return false;
        }
    }
    let lengths = base["other_bytes"]
        .as_u64()
        .zip(proof["module_bytes"].as_u64());
    read_only(saved, "retained-input-verification-v1")
        && bench["breakpoint_replay"] == breakpoint_record(saved)
        && read_only(proof, "verified-retained-sources-v1")
        && proof["files"] == files
        && proof["source_set_id"] == base["source_set_id"]
        && lengths.is_some_and(|(peers, size)| {
            size <= 1024 * 1024
                && proof["bytes"] == peers + size
                && saved["saved_bytes"]
                    .as_u64()
                    .is_some_and(|total| (peers..=peers + 1024 * 1024).contains(&total))
        })
        && saved["build_inputs_id"] == inputs["draft"]
        && saved["module_input_id"] == modules["draft"]
        && saved["origin"] == "draft"
        && latest["origin"] == "draft"
        && saved["revision"]
            .as_u64()
            .is_some_and(|n| n > 0 && latest["revision"] == n)
        && sha(&saved["selected_snapshot"])
        && saved["selected_snapshot"] == latest["selected_snapshot"]
        && sha(&saved["saved_sha256"])
        && saved["saved_sha256"] == latest["saved_sha256"]
        && read_only(latest, "retained-input-comparison-v1")
        && latest["selected_inputs_id"] == inputs["draft"]
        && latest["head_inputs_id"] == inputs["upstream"]
        && latest["module_matches"] == false
        && latest["inputs_match"] == false
        && latest["other_files_match"] == true
        && latest["descriptors_match"] == true
        && latest["same_snapshot"] == false
}

#[cfg(test)]
pub(super) fn with_sets(
    bench: &mut Value,
    layers: u64,
    files: u64,
    other_bytes: u64,
    other_hash: &str,
) {
    use serde_json::json;
    use sha2::{Digest, Sha256};
    let hash = |v: &Value| format!("{:x}", Sha256::digest(v.to_string().as_bytes()));
    for key in ["base", "upstream"] {
        let mut set = json!({"schema":1,"scope":"retained-sources-v1","layers":layers,"files":files,
            "other_bytes":other_bytes,"other_sha256":other_hash,"snapshot_input_id":bench["module_inputs"][key]});
        set["source_set_id"] = hash(&set).into();
        bench["source_sets"][key] = set;
    }
    for key in ["base", "draft", "upstream"] {
        let side = if key == "draft" { "base" } else { key };
        let input = hash(
            &json!({"schema":1,"kind":"rentgen.build-inputs","source_set_id":bench["source_sets"][side]["source_set_id"],
            "module_input_id":bench["module_inputs"][key]}),
        );
        bench["build_inputs"][key] = input.into();
    }
}

#[cfg(test)]
pub fn with_bindings(phases: &mut Value, bench: &mut Value) {
    use serde_json::json;
    with_sets(bench, 3, 14, 500, &"1".repeat(64));
    phases["restart"]["retained_inputs"] = bench["build_inputs"].clone();
    let base = &bench["source_sets"]["base"]["source_set_id"];
    for phase in ["first", "restart"] {
        phases[phase]["verified_set_id"] = base.clone();
    }
    phases["first"]["retained_inputs_checked"] = true.into();
    phases["restart"]["retained_inputs_reopened"] = true.into();
    bench["verified_draft"] = json!({"schema":1,"scope":"retained-input-verification-v1","origin":"draft","revision":1,
        "selected_snapshot":"2".repeat(64),"saved_sha256":"3".repeat(64),"live_verified":false,"write_allowed":false,
        "build_inputs_id":bench["build_inputs"]["draft"],"module_input_id":bench["module_inputs"]["draft"],"saved_bytes":600,
        "verification":{"schema":1,"scope":"verified-retained-sources-v1","files":14,"bytes":580,"module_bytes":80,
            "source_set_id":base,"live_verified":false,"write_allowed":false}});
    bench["input_comparison"] = json!({"schema":1,"scope":"retained-input-comparison-v1","origin":"draft","revision":1,
        "selected_snapshot":"2".repeat(64),"saved_sha256":"3".repeat(64),"live_verified":false,"write_allowed":false,
        "selected_inputs_id":bench["build_inputs"]["draft"],"head_inputs_id":bench["build_inputs"]["upstream"],
        "module_matches":false,"inputs_match":false,"descriptors_match":true,"other_files_match":true,"same_snapshot":false});
    bench["breakpoint_replay"] = breakpoint_record(&bench["verified_draft"]);
    let samples: Vec<_> = (0..TRIALS)
        .flat_map(|i| {
            contract::sequence(i)
                .map(|path| json!({"elapsed_us":1,"peak_job_bytes":42,"trial":i,"path":path}))
        })
        .collect();
    let h = "a".repeat(64);
    use sha2::{Digest, Sha256};
    let mut legacy = json!({"scope":"retained-compile-inputs-v1","schema":1,"draft_binding":"proposal_content_only",
        "project_id":"11111111-1111-4111-8111-111111111111","run_id":contract::LEGACY,
        "draft_id":contract::DRAFT,"operation_id":contract::SAVE,"revision":1,
        "build":"unobserved","database":"unobserved","files":3,"baseline":"passed","candidate":"diagnostics_present",
        "status":"diagnostics","snapshot_id":h,"report_sha256":h,
        "module_input_id":h,"source_set_id":h,"build_inputs_id":h,"evidence":"local_unattested",
        "runtime_dependencies":"not_fully_pinned","tests":"not_run","live_verified":false,"write_allowed":false});
    legacy["platform_executable_sha256"] =
        format!("{:x}", Sha256::digest(contract::EXECUTABLE)).into();
    legacy["candidate_sha256"] =
        format!("{:x}", Sha256::digest(contract::CANDIDATE.as_bytes())).into();
    for (phase, data) in [
        ("baseline", contract::ORIGINAL),
        ("candidate", contract::CANDIDATE),
    ] {
        let (checksum, size) = contract::inventory(data);
        legacy[format!("{phase}_input_sha256")] = checksum.into();
        legacy[format!("{phase}_bytes")] = size.into();
    }
    let (proposal, ticket) = contract::identities(&legacy);
    legacy["proposal_content_id"] = proposal.into();
    let mut proof = legacy.clone();
    proof["run_id"] = contract::RUN.into();
    proof["report_sha256"] = "c".repeat(64).into();
    proof["draft_binding"] = "saved_operation".into();
    proof["binding_id"] = ticket.into();
    bench["compile_inputs"] = json!({"scope":"installed-reader-synthetic-compile-v2","native_executed":false,
        "samples":samples,"legacy":legacy,"proof":proof});
}
