//! Package only the compiled, accepted module and notices. No editor profile files.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{env, fs, path::Path, process::Command};

fn accepted(receipt: &Value, commit: &str, bytes: &[u8]) -> bool {
    let sha = format!("{:x}", Sha256::digest(bytes));
    commit.len() == 40
        && commit.bytes().all(|b| b.is_ascii_hexdigit())
        && receipt["source_commit"] == commit
        && receipt["accepted"] == true
        && receipt["exact_source_and_installed_bytes_verified"] == true
        && receipt["all_editor_process_trees_closed"] == true
        && receipt["artifact_bindings"]["workbench_wasm_sha256"] == sha
}

fn notices() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO"))
        .current_dir(&root)
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--format-version=1",
            "--filter-platform",
            "wasm32-unknown-unknown",
            "--manifest-path",
            "rust/workbench-runtime/Cargo.toml",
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
            "LICENSE-UNICODE",
            "COPYRIGHT",
        ] {
            let path = root.join(file);
            if path.is_file() {
                result.push_str(&fs::read_to_string(path).unwrap());
                result.push('\n');
                found = true;
            }
        }
        assert!(found, "Missing notice for {name}");
    }
    result
}

fn main() {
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
    let licenses = notices();
    let out = Path::new(&out);
    fs::create_dir(out).unwrap();
    fs::write(out.join("workbench.wasm"), bytes).unwrap();
    fs::write(out.join("NOTICES.txt"), licenses).unwrap();
}

#[test]
fn reject_substitution_or_incomplete_acceptance() {
    use serde_json::json;
    let commit = "a".repeat(40);
    let bytes = b"module";
    let mut receipt = json!({"accepted":true,"source_commit":commit,
        "exact_source_and_installed_bytes_verified":true, "all_editor_process_trees_closed":true,
        "artifact_bindings":{"workbench_wasm_sha256":format!("{:x}",Sha256::digest(bytes))}});
    assert!(accepted(&receipt, &commit, bytes));
    assert!(!accepted(&receipt, &commit, b"different"));
    assert!(!accepted(&receipt, &"b".repeat(40), bytes));
    receipt["accepted"] = json!(false);
    assert!(!accepted(&receipt, &commit, bytes));
}

#[test]
fn notice_inventory_uses_locked_dependencies() {
    let text = notices();
    assert!(text.contains("--- sha2 0.10.9 ---"));
    assert!(text.contains("--- simdutf8 0.1.5 ---"));
    assert!(text.contains("--- unicode-normalization 0.1.25 ---"));
    assert!(!text.contains(env!("CARGO_MANIFEST_DIR")));
}
