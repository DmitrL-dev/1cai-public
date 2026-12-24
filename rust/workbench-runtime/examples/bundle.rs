//! Package only the compiled, accepted module and notices. No editor profile files.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{env, fs, path::Path, process::Command};
#[path = "support/measurements.rs"]
mod measurements;
#[path = "support/portable.rs"]
mod portable;
#[path = "support/preview_fixture.rs"]
mod preview_fixture;
#[path = "support/preview_module.rs"]
mod preview_module;
#[path = "support/retained_receipts.rs"]
mod retained_receipts;

fn editor_queries_checked(receipt: &Value) -> bool {
    receipt["phases"]["first"]["unlinked_opened"] == true
        && receipt["phases"]["restart"]["unlinked_reopened"] == true
        && receipt["phases"]["restart"]["unlinked_delta"] == true
        && receipt["phases"]["first"]["descriptor_identity"] == true
        && receipt["phases"]["first"]["module_input_bound"] == true
        && receipt["phases"]["restart"]["module_input_reopened"] == true
        && receipt["phases"]["restart"]["descriptor_reopened"] == true
        && receipt["phases"]["restart"]["edt_identity"] == true
        && receipt["phases"]["restart"]["bsl_update_preview"] == true
        && receipt["phases"]["restart"]["bsl_update_conflict"] == true
        && receipt["phases"]["restart"]["bsl_update_resolution"] == true
        && receipt["phases"]["restart"]["git_verified"] == true
        && receipt["phases"]["restart"]["git_return_dirty"] == true
        && measurements::git_proof_valid(&receipt["phases"]["restart"]["git_proof"])
        && ["git_sha256", "git_fixture_sha256"].iter().all(|key| {
            receipt["artifact_bindings"][key].as_str().is_some_and(|v| {
                v.len() == 64
                    && v.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
        })
        && receipt["phases"]["restart"]["bsl_update_read_only"] == true
}

fn accepted(receipt: &Value, commit: &str, bytes: &[u8]) -> bool {
    let sha = format!("{:x}", Sha256::digest(bytes));
    commit.len() == 40
        && commit.bytes().all(|b| b.is_ascii_hexdigit())
        && receipt["source_commit"] == commit
        && receipt["accepted"] == true
        && receipt["exact_source_and_installed_bytes_verified"] == true
        && receipt["all_editor_process_trees_closed"] == true
        && editor_queries_checked(receipt)
        && receipt["phases"]["first"]["revision_states"] == true
        && receipt["phases"]["first"]["bsl_cancel_requested"] == true
        && receipt["phases"]["restart"]["bsl_unknown_reopened"] == true
        && receipt["phases"]["restart"]["revision_reopened"] == true
        && receipt["artifact_bindings"]["workbench_wasm_sha256"] == sha
}

fn unlinked_event() -> Value {
    serde_json::json!({
        "form_sha256":"dcbf8c2ca4ddeb773ccc4a2dcb5803018ada4d402b8b00d33e259f0a92573b57",
        "module_sha256":"7a2128df745eb87edc69b08b20999798fed7ae4ae082107a3eb63e63acbe7121",
        "event_ordinal":2,"form_line":2,"hint_line":5,"evidence":"COMMENTED_DECLARATION","line":null
    })
}

fn native_verified(editor: &Value, bench: &Value, commit: &str, bytes: &[u8]) -> bool {
    let sha = format!("{:x}", Sha256::digest(bytes));
    commit.len() == 40
        && commit.bytes().all(|b| b.is_ascii_hexdigit())
        && editor["source_commit"] == commit
        && bench["source_commit"] == commit
        && editor["accepted"] == true
        && editor["exact_source_and_installed_bytes_verified"] == true
        && editor["all_editor_process_trees_closed"] == true
        && editor_queries_checked(editor)
        && editor["phases"]["restart"]["git_proof"] == bench["git_proof"]
        && bench["installed_mcp_identity_matched"] == true
        && bench["installed_mcp_module_source_matched"] == true
        && retained_receipts::retained(&editor["phases"], bench)
        && editor["phases"]["first"]["semantic_cold"] == true
        && editor["phases"]["restart"]["semantic_reopen"] == true
        && editor["phases"]["restart"]["semantic_delta"] == true
        && editor["phases"]["restart"]["source_batch_compare"] == true
        && editor["phases"]["restart"]["metadata_index"] == true
        && editor["phases"]["first"]["text_index"] == true
        && editor["phases"]["restart"]["text_index"] == true
        && bench["installed_mcp_text_matched"] == true
        && bench["installed_mcp_unlinked_matched"] == true
        && bench["unlinked_event"] == unlinked_event()
        && bench["schema"] == 3
        && bench["baseline_commit"] == measurements::BASE
        && bench["installed_mcp_metadata_matched"] == true
        && measurements::session_counts_valid(&bench["session_counts"])
        && bench["samples"]
            .as_array()
            .and_then(|s| measurements::medians(s))
            .is_some_and(|m| m == bench["medians"])
        && bench["installed_mcp_batch_matched"] == true
        && editor["artifact_bindings"]["semantic_module_sha256"] == sha
        && bench["semantic_module_sha256"] == sha
        && bench["wheel_sha256"]
            .as_str()
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        && bench["wheel_sha256"] == editor["artifact_bindings"]["wheel_sha256"]
        && bench["identical_results_and_images"] == true
        && bench["installed_mcp_reopened_editor_index"] == true
}

fn notices(platform: &str, manifest_path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO"))
        .current_dir(&root)
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--format-version=1",
            "--filter-platform",
            platform,
            "--manifest-path",
            manifest_path,
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let manifest: Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut result = fs::read_to_string(root.join("LICENSE")).unwrap();
    for package in manifest["packages"].as_array().unwrap() {
        if package["source"].is_null() {
            continue;
        }
        let name = package["name"].as_str().unwrap();
        let version = package["version"].as_str().unwrap();
        let root = Path::new(package["manifest_path"].as_str().unwrap())
            .parent()
            .unwrap();
        result.push_str(&format!("\n\n--- {name} {version} ---\n"));
        let mut found = false;
        for file in [
            "LICENSE-MIT",
            "LICENSE-MIT.md",
            "LICENSE",
            "LICENSE.md",
            "LICENSE-UNICODE",
            "COPYRIGHT",
            "NOTICES.md",
        ] {
            let path = root.join(file);
            if path.is_file() {
                result.push_str(&fs::read_to_string(path).unwrap());
                result.push('\n');
                found = true;
            }
        }
        assert!(found, "Missing notice for {name}");
        // These versions have additional source notices in the reviewed
        // input-core inventory. Keep them alongside the crate license.
        let extra = match (name, version) {
            ("flate2", "1.1.9") => include_str!("../../input-core/licenses/flate2-1.1.9/source-notices/src/bufreader.rs.lines-1-9.txt"),
            ("hashbrown", "0.17.1") => include_str!("../../input-core/licenses/hashbrown-0.17.1/source-notices/src/control/group/generic.rs.lines-106-107.txt"),
            ("simd-adler32", "0.3.9") => include_str!("../../input-core/licenses/simd-adler32-0.3.9/source-notices/src/imp/neon.rs.lines-76-77.txt"),
            _ => "",
        };
        result.push_str(extra);
    }
    result
}

fn main() {
    if env::args().nth(1).as_deref() == Some("linux-semantic") {
        return portable::package(&env::args().skip(2).collect::<Vec<_>>());
    }
    if let [mode, editor, measurements, commit, lib, out] =
        env::args().skip(1).collect::<Vec<_>>().as_slice()
    {
        assert_eq!(mode, "semantic");
        let read = |p: &str| serde_json::from_slice(&fs::read(p).unwrap()).unwrap();
        let bytes = fs::read(lib).unwrap();
        assert!(native_verified(
            &read(editor),
            &read(measurements),
            commit,
            &bytes
        ));
        let text = notices("x86_64-pc-windows-msvc", "rust/semantic-core/Cargo.toml");
        assert!(text.contains("--- pyo3 0.29.0 ---"));
        let out = Path::new(out);
        fs::create_dir(out).unwrap();
        fs::write(out.join("_rentgen_semantic.pyd"), bytes).unwrap();
        fs::write(out.join("NOTICES.txt"), text).unwrap();
        return;
    }
    let [receipt, commit, wasm, out]: [String; 4] = env::args()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .expect("acceptance.json commit input.wasm output-dir");
    let receipt: Value = serde_json::from_slice(&fs::read(receipt).unwrap()).unwrap();
    let bytes = fs::read(wasm).unwrap();
    assert!(
        accepted(&receipt, &commit, &bytes),
        "Windows acceptance does not cover these bytes"
    );
    let licenses = notices(
        "wasm32-unknown-unknown",
        "rust/workbench-runtime/Cargo.toml",
    );
    let out = Path::new(&out);
    fs::create_dir(out).unwrap();
    fs::write(out.join("workbench.wasm"), bytes).unwrap();
    fs::write(out.join("NOTICES.txt"), licenses).unwrap();
}

#[cfg(test)]
fn git_proof() -> Value {
    serde_json::json!({"plan_id":"1".repeat(64),"comparison_id":"2".repeat(64),
        "evidence_id":"3".repeat(64),"selection_id":"4".repeat(64),"selection_evidence_id":"5".repeat(64),
        "resolution_id":"6".repeat(64),"resolution_comparison_id":"7".repeat(64),
        "merge_evidence_id":"8".repeat(64),"merge_comparison_id":"9".repeat(64),
        "merge_resolution_evidence_id":"a".repeat(64),"merge_resolution_comparison_id":"b".repeat(64),
        "file_plan_id":"c".repeat(64),"file_evidence_id":"d".repeat(64),
        "common_review_id":"e".repeat(64),"form_review_id":"f".repeat(64),
        "renamed_plan_id":"00".repeat(32),
        "renamed_evidence_id":"01".repeat(32),
        "move_review_id":"02".repeat(32),
        "xml_review_id":"03".repeat(32),
        "edt_review_id":"04".repeat(32),"layer_review_id":"05".repeat(32)})
}

#[test]
fn reject_substitution_or_incomplete_acceptance() {
    use serde_json::json;
    let commit = "a".repeat(40);
    let bytes = b"module";
    let mut receipt = json!({"accepted":true,"source_commit":commit,
        "phases":{"first":{"revision_states":true,"bsl_cancel_requested":true,"descriptor_identity":true,"module_input_bound":true},
            "restart":{"revision_reopened":true,"bsl_unknown_reopened":true,"descriptor_reopened":true,"edt_identity":true,"module_input_reopened":true,
            "bsl_update_preview":true,"bsl_update_conflict":true,"bsl_update_resolution":true,"bsl_update_read_only":true}},
        "exact_source_and_installed_bytes_verified":true, "all_editor_process_trees_closed":true,
        "artifact_bindings":{"workbench_wasm_sha256":format!("{:x}",Sha256::digest(bytes)),
            "git_sha256":"a".repeat(64),"git_fixture_sha256":"b".repeat(64)}});
    receipt["phases"]["first"]["unlinked_opened"] = json!(true);
    receipt["phases"]["restart"]["unlinked_reopened"] = json!(true);
    receipt["phases"]["restart"]["unlinked_delta"] = json!(true);
    receipt["phases"]["restart"]["git_verified"] = json!(true);
    receipt["phases"]["restart"]["git_return_dirty"] = json!(true);
    receipt["phases"]["restart"]["git_proof"] = git_proof();
    assert!(accepted(&receipt, &commit, bytes));
    assert!(!accepted(&receipt, &commit, b"different"));
    assert!(!accepted(&receipt, &"b".repeat(40), bytes));
    for (phase, flag) in [
        ("first", "unlinked_opened"),
        ("restart", "unlinked_reopened"),
        ("restart", "unlinked_delta"),
        ("first", "revision_states"),
        ("first", "descriptor_identity"),
        ("first", "module_input_bound"),
        ("restart", "module_input_reopened"),
        ("restart", "descriptor_reopened"),
        ("restart", "edt_identity"),
        ("restart", "bsl_update_preview"),
        ("restart", "bsl_update_conflict"),
        ("restart", "bsl_update_resolution"),
        ("restart", "git_verified"),
        ("restart", "git_return_dirty"),
        ("restart", "git_proof"),
        ("restart", "bsl_update_read_only"),
        ("first", "bsl_cancel_requested"),
        ("restart", "bsl_unknown_reopened"),
        ("restart", "revision_reopened"),
    ] {
        let mut missing = receipt.clone();
        missing["phases"][phase][flag] = json!(false);
        assert!(!accepted(&missing, &commit, bytes));
    }
    let mut alias = receipt.clone();
    alias["phases"]["restart"]["git_proof"]["selection_id"] = json!("2".repeat(64));
    assert!(!accepted(&alias, &commit, bytes));
    for key in [
        "merge_evidence_id",
        "merge_comparison_id",
        "merge_resolution_evidence_id",
        "merge_resolution_comparison_id",
        "file_plan_id",
        "file_evidence_id",
        "common_review_id",
        "form_review_id",
        "renamed_plan_id",
        "renamed_evidence_id",
        "move_review_id",
        "xml_review_id",
        "edt_review_id",
        "layer_review_id",
    ] {
        let mut missing = receipt.clone();
        missing["phases"]["restart"]["git_proof"]
            .as_object_mut()
            .unwrap()
            .remove(key);
        assert!(!accepted(&missing, &commit, bytes));
        let mut substituted = receipt.clone();
        substituted["phases"]["restart"]["git_proof"][key] = json!("2".repeat(64));
        assert!(!accepted(&substituted, &commit, bytes));
    }
    for key in ["git_sha256", "git_fixture_sha256"] {
        let mut missing = receipt.clone();
        missing["artifact_bindings"][key] = Value::Null;
        assert!(!accepted(&missing, &commit, bytes));
    }
    receipt["accepted"] = json!(false);
    assert!(!accepted(&receipt, &commit, bytes));
}

#[test]
#[cfg(unix)]
fn linux_core_credits_platform_dependencies() {
    let text = notices("x86_64-unknown-linux-gnu", "rust/semantic-core/Cargo.toml");
    for name in ["nix 0.29.0", "cfg_aliases 0.2.2", "bitflags 2.13.2"] {
        let label = format!("--- {name} ---\n");
        let (_, rest) = text.split_once(&label).expect("missing locked dependency");
        let license = rest.split("\n--- ").next().unwrap();
        assert!(license.contains("Permission is hereby granted"), "{name}");
        if name.starts_with("cfg_aliases ") {
            assert!(license.contains("tectonic_cfg_support"));
        }
    }
    for (name, notice) in [
        ("zip 7.2.0", "Mathijs van de Nes"),
        ("simd-adler32 0.3.9", "Marvin Countryman"),
        ("simd-adler32 0.3.9", "Chromium zlib"),
        ("flate2 1.1.9", "Rust Project Developers"),
        ("hashbrown 0.17.1", "bithacks.html"),
    ] {
        let label = format!("--- {name} ---\n");
        let (_, rest) = text.split_once(&label).expect("missing archive dependency");
        assert!(
            rest.split("\n--- ").next().unwrap().contains(notice),
            "{name}"
        );
    }
}

#[test]
fn notice_inventory_uses_locked_dependencies() {
    let text = notices(
        "wasm32-unknown-unknown",
        "rust/workbench-runtime/Cargo.toml",
    );
    assert!(text.contains("--- sha2 0.10.9 ---"));
    assert!(text.contains("--- simdutf8 0.1.5 ---"));
    assert!(text.contains("--- unicode-normalization 0.1.25 ---"));
    assert!(!text.contains(env!("CARGO_MANIFEST_DIR")));
}

#[test]
fn native_bundle_needs_both_receipts_and_same_wheel() {
    use serde_json::json;
    let (commit, wheel) = ("a".repeat(40), "1".repeat(64));
    let sha = format!("{:x}", Sha256::digest(b"module"));
    let editor = json!({"accepted":true,"source_commit":commit,"exact_source_and_installed_bytes_verified":true,
        "all_editor_process_trees_closed":true,"phases":{"first":{"semantic_cold":true,"text_index":true,"descriptor_identity":true,"module_input_bound":true},
        "restart":{"semantic_reopen":true,"semantic_delta":true,"source_batch_compare":true,"metadata_index":true,"text_index":true,"module_input_reopened":true,
            "descriptor_reopened":true,"edt_identity":true,
            "bsl_update_preview":true,"bsl_update_conflict":true,"bsl_update_resolution":true,"bsl_update_read_only":true}},
        "artifact_bindings":{"semantic_module_sha256":sha,"wheel_sha256":wheel,
            "git_sha256":"a".repeat(64),"git_fixture_sha256":"b".repeat(64)}});
    let mut editor = editor;
    editor["phases"]["first"]["unlinked_opened"] = json!(true);
    editor["phases"]["restart"]["unlinked_reopened"] = json!(true);
    editor["phases"]["restart"]["unlinked_delta"] = json!(true);
    editor["phases"]["restart"]["git_verified"] = json!(true);
    editor["phases"]["restart"]["git_return_dirty"] = json!(true);
    editor["phases"]["restart"]["git_proof"] = git_proof();
    let mut probe = measurements::fixture();
    let attestations = json!({"schema":3,"source_commit":commit,"semantic_module_sha256":sha,"wheel_sha256":wheel,
        "installed_mcp_unlinked_matched":true,"unlinked_event":unlinked_event(),
        "git_proof":git_proof(),
        "installed_mcp_module_source_matched":true,
        "module_inputs":{"base":"a".repeat(64),"draft":"b".repeat(64),"upstream":"c".repeat(64)},
        "installed_mcp_metadata_matched":true,"installed_mcp_text_matched":true,"installed_mcp_identity_matched":true,
        "identical_results_and_images":true,"installed_mcp_reopened_editor_index":true,"installed_mcp_batch_matched":true});
    probe
        .as_object_mut()
        .unwrap()
        .extend(attestations.as_object().unwrap().clone());
    retained_receipts::with_bindings(&mut editor["phases"], &mut probe);
    assert!(native_verified(&editor, &probe, &commit, b"module"));
    for pointer in [
        "/phases/first/unlinked_opened",
        "/phases/restart/unlinked_reopened",
        "/phases/restart/unlinked_delta",
    ] {
        let mut missing = editor.clone();
        *missing.pointer_mut(pointer).unwrap() = json!(false);
        assert!(!native_verified(&missing, &probe, &commit, b"module"));
    }
    for key in unlinked_event().as_object().unwrap().keys() {
        let mut changed = probe.clone();
        changed["unlinked_event"][key] = json!(1);
        assert!(!native_verified(&editor, &changed, &commit, b"module"));
    }
    for field in [
        "installed_mcp_unlinked_matched",
        "unlinked_event",
        "installed_mcp_identity_matched",
        "installed_mcp_module_source_matched",
        "module_inputs",
        "source_sets",
        "build_inputs",
        "verified_draft",
        "breakpoint_replay",
        "input_comparison",
        "compile_inputs",
        "git_proof",
        "installed_mcp_text_matched",
        "installed_mcp_metadata_matched",
        "medians",
        "samples",
        "session_counts",
        "baseline_commit",
    ] {
        let mut missing = probe.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(!native_verified(&editor, &missing, &commit, b"module"));
    }
    for pointer in [
        "/source_sets/base/source_set_id",
        "/build_inputs/upstream",
        "/verified_draft/verification/bytes",
        "/breakpoint_replay/native_executed",
        "/breakpoint_replay/write_allowed",
        "/breakpoint_replay/build_inputs_id",
        "/breakpoint_replay/points/0/requested/line",
        "/breakpoint_replay/points/1/state",
        "/breakpoint_replay/points/2/requested/column",
        "/breakpoint_replay/changes/connection_id",
        "/breakpoint_replay/changes/process_instance_id",
        "/breakpoint_replay/changes/revision",
        "/input_comparison/other_files_match",
        "/compile_inputs/proof/evidence",
        "/compile_inputs/proof/operation_id",
        "/compile_inputs/proof/run_id",
        "/compile_inputs/proof/draft_binding",
        "/compile_inputs/proof/binding_id",
        "/compile_inputs/legacy/report_sha256",
        "/compile_inputs/legacy/baseline_input_sha256",
        "/compile_inputs/legacy/draft_binding",
        "/compile_inputs/native_executed",
        "/compile_inputs/samples/1/path",
        "/compile_inputs/samples/2/peak_job_bytes",
    ] {
        let mut wrong = probe.clone();
        *wrong.pointer_mut(pointer).unwrap() = Value::Null;
        assert!(
            !native_verified(&editor, &wrong, &commit, b"module"),
            "{pointer}"
        );
    }
    let mut wrong = probe.clone();
    for name in ["proof", "legacy"] {
        wrong["compile_inputs"][name]["baseline_input_sha256"] = json!("e".repeat(64));
    }
    assert!(!native_verified(&editor, &wrong, &commit, b"module"));
    let mut wrong = probe.clone();
    wrong["compile_inputs"]["proof"]["binding_id"] = json!("a".repeat(64));
    assert!(!native_verified(&editor, &wrong, &commit, b"module"));
    let mut wrong = probe.clone();
    wrong["git_proof"]["plan_id"] = json!("a".repeat(64));
    assert!(!native_verified(&editor, &wrong, &commit, b"module"));
    let mut wrong = probe.clone();
    wrong["module_inputs"]["draft"] = wrong["module_inputs"]["base"].clone();
    assert!(!native_verified(&editor, &wrong, &commit, b"module"));
    let mut wrong = probe.clone();
    wrong["medians"]["cold"]["after"]["processes"] = json!(1);
    assert!(!native_verified(&editor, &wrong, &commit, b"module"));
    probe["installed_mcp_batch_matched"] = json!(false);
    assert!(!native_verified(&editor, &probe, &commit, b"module"));
    probe["installed_mcp_batch_matched"] = json!(true);
    assert!(!native_verified(&editor, &probe, &commit, b"replacement"));
    probe["installed_mcp_reopened_editor_index"] = json!(false);
    assert!(!native_verified(&editor, &probe, &commit, b"module"));
    probe["installed_mcp_reopened_editor_index"] = json!(true);
    probe["wheel_sha256"] = json!("2".repeat(64));
    assert!(!native_verified(&editor, &probe, &commit, b"module"));
}
